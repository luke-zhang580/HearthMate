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
/// `MEND_304` 塔雅·陆行（战吼计次，Q17 5b）。Q17 5a 魔网以后往这里加，不改事件形状。
const POWER_BLOCK_END_CARD_IDS: [&str; 2] = ["BE_036", "MEND_304"];
/// 发 [`PowerEvent::SubSpellEnd`] 的特效 prefab（`SpellPrefabGUID=`
/// 冒号前的名字）。特效每局几千条，只转发消费侧登记过的：黑角 `CATA_720` 的牌库清单修正、
/// 动物伙伴缓冲实体（塔雅 `MEND_304` / Q17 5b）。
const SUB_SPELL_PREFABS: [&str; 3] = [
    "ReuseFX_Generic_DeckAE_DeckBurn_SourceSide_Super",
    "CATAFX_TamePet_Reveal_Super",
    "CATAFX_TamePet_Reveal_Fadeout_Super",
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

/// 入口归一：这些数值写法（与构筑的 `CANT_PLAY`）在 [`PowerLogParser::apply_tag`] 入口改成规范名再存，
/// 之后的存取与转发只认名字。其余数值写法按原样存，由 [`wp1c_tag_name`] / [`be_tag_name`] 与
/// `tag_by_alias` 两种写法都认：日志对同一标签混用名字与数值时两种写法各存一份，并进入口会改变读到的值。
fn stored_tag_name(tag: &str, bg: bool) -> &str {
    match tag {
        "CANT_PLAY" | "231" if !bg => "COUNTER",
        "340" => "COUNTER",
        "267" => "CARD_TARGET",
        "1524" => "CORRUPT",
        "1551" => "CORRUPTED_CARD",
        "4572" => "CRAFTABLE_FIRST_HALF_DBID",
        "4573" => "CRAFTABLE_SECOND_HALF_DBID",
        "418" => "NUM_RESOURCES_SPENT_THIS_GAME",
        "4288" => "LEYLINE_EFFECT_INCREASE",
        "4283" => "LEYLINE_EXTRA_TRIGGER",
        "4629" => "EXTRA_ANIMAL_COMPANION",
        "3559" => "ASTEROID_EXTRA_DAMAGE",
        "4830" => "HIDDEN_SCRIPT_DATA_4",
        "4831" => "HIDDEN_SCRIPT_DATA_5",
        "4832" => "HIDDEN_SCRIPT_DATA_6",
        "1336" => "HAS_BEEN_REBORN",
        "3567" => "IS_NIGHTMARE_BONUS",
        "2921" => "TAG_SCRIPT_DATA_NUM_6",
        "3563" => "LAUNCHPAD",
        "316" => "PARENT_CARD",
        "955" => "USE_ALTERNATE_CARD_TEXT",
        "1078" => "DISPLAY_CARD_ON_MOUSEOVER",
        "4" => "TAG_SCRIPT_DATA_ENT_1",
        "4240" => "SHATTERED",
        "534" => "QUEST_PROGRESS",
        "535" => "QUEST_PROGRESS_TOTAL",
        "4914" => "BACON_OLD_GOD_ATTACK",
        "4915" => "BACON_OLD_GOD_HEALTH",
        name => name,
    }
}

/// 挂在实体上、按该实体 CONTROLLER 记到玩家名下的计数（HDT 同口径：只认正值）。定义块里的值等
/// 收尾再发，那时 CONTROLLER 才就位。
const CONTROLLER_COUNTER_TAGS: [&str; 3] = [
    "LEYLINE_EFFECT_INCREASE",
    "LEYLINE_EXTRA_TRIGGER",
    "EXTRA_ANIMAL_COMPANION",
];

/// 按实体转发的构筑标签的取值规则：
/// 整个值必须是整数（[`strict_int`]）；`HAS_BEEN_REBORN` / `IS_NIGHTMARE_BONUS` / `DISPLAY_CARD_ON_MOUSEOVER`
/// （关联牌 dbfId，0 = 没有）/ `TAG_SCRIPT_DATA_ENT_1`（实体 id）只发正值；`SHATTERED` 只发 1；
/// 其余 0 与负值照发。不发的返回 `None`。
fn constructed_entity_tag_value(tag: &str, value: &str) -> Option<i64> {
    let value = strict_int(value)?;
    let accepted = match tag {
        "HAS_BEEN_REBORN"
        | "IS_NIGHTMARE_BONUS"
        | "DISPLAY_CARD_ON_MOUSEOVER"
        | "TAG_SCRIPT_DATA_ENT_1" => value > 0,
        "SHATTERED" => value == 1,
        _ => true,
    };
    accepted.then_some(value)
}

/// 奥秘职业 / 锁定、反制、预备、兆示等转发标签的规范名（名字或数值写法 → 名字）；不认领的返回 `None`。
///
/// `IMBUES_THIS_GAME` 的名字写法走原有分支，这里只认领它的数值写法 `3527`。
/// 构筑的 `CANT_PLAY`（231）与 `340` 已在入口规范成 `COUNTER`（[`stored_tag_name`]）；战棋不认领 `CANT_PLAY`。
fn wp1c_tag_name(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "CLASS" | "199" => "CLASS",
        "SECRET_LOCKED" | "2676" => "SECRET_LOCKED",
        "COUNTER" => "COUNTER",
        "PREPARE" | "4354" => "PREPARE",
        "PREPARE_REVEALED" | "4459" => "PREPARE_REVEALED",
        "HERALD_COLOSSAL_AMOUNT" | "4327" => "HERALD_COLOSSAL_AMOUNT",
        "3527" => "IMBUES_THIS_GAME",
        _ => return None,
    })
}

/// 拼装随从诊断每局最多记几个实体。
const ASSEMBLE_NOTES_MAX: usize = 20;

/// 拼装随从两半的 dbf 标签：换身份时一并作废，定义收尾后按新身份补发。
const CRAFTABLE_HALF_TAGS: [&str; 2] = ["CRAFTABLE_FIRST_HALF_DBID", "CRAFTABLE_SECOND_HALF_DBID"];

/// 37.0（黑暗帝国的统治）新标签与泰坦技能标签的规范名：名字或数值写法 → （名字，是否转发）；
/// 不认领的返回 `None`。不转发的几项只用于「按数字收到」诊断（见 [`PowerLogParser::note_be_tag_form`]）。
///
/// 泰坦技能 1–3 与古神技能 1–3 是同一组 GameTag（37.0 新名 `ACTIVATABLE_MINION_ABILITY_USED_n`），统一成泰坦旧名；
/// 第 4 项只有新名。拼装两半的数值写法 `4572` / `4573` 已在入口规范成名字（[`stored_tag_name`]）。
fn be_tag_name(tag: &str) -> Option<(&'static str, bool)> {
    Some(match tag {
        "TITAN_ABILITY_USED_1" | "ACTIVATABLE_MINION_ABILITY_USED_1" | "3140" => {
            ("TITAN_ABILITY_USED_1", true)
        }
        "TITAN_ABILITY_USED_2" | "ACTIVATABLE_MINION_ABILITY_USED_2" | "3141" => {
            ("TITAN_ABILITY_USED_2", true)
        }
        "TITAN_ABILITY_USED_3" | "ACTIVATABLE_MINION_ABILITY_USED_3" | "3142" => {
            ("TITAN_ABILITY_USED_3", true)
        }
        "ACTIVATABLE_MINION_ABILITY_USED_4" | "4790" => ("ACTIVATABLE_MINION_ABILITY_USED_4", true),
        "CTHUN_ABILITY1_USED" | "4527" => ("CTHUN_ABILITY1_USED", true),
        "CTHUN_ABILITY2_USED" | "4760" => ("CTHUN_ABILITY2_USED", true),
        "CTHUN_ABILITY3_USED" | "4769" => ("CTHUN_ABILITY3_USED", true),
        "CTHUN_ABILITY4_USED" | "4770" => ("CTHUN_ABILITY4_USED", true),
        "CRAFTABLE_FIRST_HALF_DBID" => ("CRAFTABLE_FIRST_HALF_DBID", true),
        "CRAFTABLE_SECOND_HALF_DBID" => ("CRAFTABLE_SECOND_HALF_DBID", true),
        "ASSEMBLE_TARGET" | "4694" => ("ASSEMBLE_TARGET", true),
        "ASSEMBLED_MINION" | "4957" => ("ASSEMBLED_MINION", true),
        "ACTIVATABLE_MINION" | "4786" => ("ACTIVATABLE_MINION", false),
        "OLD_GOD" | "4754" => ("OLD_GOD", false),
        "OLD_GOD_TEXT" | "4528" => ("OLD_GOD_TEXT", false),
        "ASSEMBLE" | "CRAFT" | "4556" => ("ASSEMBLE", false),
        "CRAFTABLE_OUTPUT_POWER" | "4533" => ("CRAFTABLE_OUTPUT_POWER", false),
        _ => return None,
    })
}

/// 终态区：进入后实体不再回到对局（`SETASIDE` 不算，战棋阵容缓存会取回）。
fn is_terminal_zone(zone: &str) -> bool {
    zone == "GRAVEYARD" || zone == "REMOVEDFROMGAME"
}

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

/// 构筑实体入场后（独立 ZONE 变化、推迟到块尾的打出、定义块入场或在场揭示）按卡牌类型补发的
/// 缓存数值标签，顺序即事件顺序：随从攻 / 血 / 伤害，武器另带耐久，地标带冷却。关键词不在这里——
/// 由 `emit_cached_keywords` 在数值标签之后单独补发；数值表不放关键词，避免两路混入，
/// `constructed_play_tags_hold_no_keywords` 用例把关。
fn constructed_play_tags(card_type: Option<&str>) -> &'static [&'static str] {
    match card_type {
        Some("WEAPON") => &["ATK", "HEALTH", "DURABILITY", "DAMAGE"],
        Some("LOCATION") => &["HEALTH", "DAMAGE", "LOCATION_ACTION_COOLDOWN"],
        _ => &["ATK", "HEALTH", "DAMAGE"],
    }
}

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

fn zero_fill_bit(tag: &str) -> ZeroFillBits {
    ZERO_FILL_TAGS
        .iter()
        .position(|t| *t == tag)
        .map_or(0, |i| 1 << i)
}

fn zero_fill_tags(bits: ZeroFillBits) -> impl Iterator<Item = &'static str> {
    ZERO_FILL_TAGS
        .into_iter()
        .enumerate()
        .filter(move |(i, _)| bits & (1 << i) != 0)
        .map(|(_, tag)| tag)
}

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
re!(RE_META_INFO, r"^Info\[[0-9]+\] = (.+)$");
re!(
    RE_SUB_SPELL_START,
    r"^SUB_SPELL_START - SpellPrefabGUID=(\S+) Source=(\S+) TargetCount=(\S+)"
);
re!(RE_SUB_SPELL_TARGET, r"^Targets\[[0-9]+\] = (.+)$");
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

#[derive(Debug, Clone, Default)]
struct HsEntity {
    card_id: String,
    tags: IndexMap<String, String>,
    origin: crate::events::EntityOriginObservation,
}

#[derive(Debug, Clone)]
struct PlayerSlot {
    player_id: i64,
    entity_id: i64,
    name: Option<String>,
}

#[derive(Debug, Clone)]
struct PlayFrame {
    block_type: String,
    entity_id: i64,
    /// ATTACK 的伤害目标、PLAY 已观察到的目标实体，或 POWER 块 `BLOCK_START` 的 `Target=` 实体
    /// （只读引用里的 id，`Target=0` / 缺省为 `None`；[`PowerLogParser::emit_power_block_end`]）。
    target_entity_id: Option<i64>,
    play_target: crate::events::PlayTargetObservation,
    play_target_conflicted: bool,
    /// 块序号（[`PowerLogParser::block_seq`] 单调递增）：同一次效果 = 同一个块。
    seq: i64,
    /// 块开始时发起者的控制者（玩家实体取其 PlayerID；GameEntity / 未知为 0）。
    actor_controller: i64,
    /// PLAY 的实际付款；对手付费后才 SHOW_ENTITY，需到块尾按已公开类型结算。
    payment: Option<(i64, i64, i64)>,
    /// None before the first Zone; Some(None) freezes an observed Zone without payment.
    first_zone_payment: Option<Option<i64>>,
    payment_cancelled: bool,
    payment_published: bool,
    payment_order: Option<u64>,
    /// 明确的奥秘触发；空身份等同块 SHOW_ENTITY，发出后清空。
    secret_trigger: Option<String>,
    secret_identity_changed: bool,
}

/// 一段进行中的特效（`SUB_SPELL_START` … `SUB_SPELL_END`）。
#[derive(Debug, Clone)]
struct SubSpellFrame {
    /// `SpellPrefabGUID=` 冒号前的名字。
    prefab: String,
    /// `Source=` 的实体；`Source=0` 时是所在块的发起实体，不在块内则为 0。
    source_entity_id: i64,
    /// 开始时的块栈深度：所在块先于 `SUB_SPELL_END` 结束（损坏日志）时随块丢弃。
    depth: usize,
    /// `Targets[i] = …` 行的实体 id，按行序。
    targets: Vec<i64>,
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

/// 一个实体定义 / 揭示块的延迟事件。头部一次建立，收尾或重置一次消费，
/// 不让上一个实体的区移动、身份与计数标记留到下一块。
#[derive(Debug, Default)]
struct PendingEntityDefinition {
    id: i64,
    is_create: bool,
    origin_fresh: bool,
    synthesized_snapshot: bool,
    /// 实时更新定义的头部事实；创建快照和开局定义不构成新的牌库观察。
    live_deck_reveal: bool,
    revealed: bool,
    identity_changed: bool,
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

/* ------------------------------------------------------------ 解析器 */

/// Power.log 解析器。
#[derive(Debug, Default)]
pub struct PowerLogParser {
    /// 有界的上一顶层 PLAY；仅 GAME_RESET 的明确来源可以恢复。
    action_checkpoint: Option<rewind::ActionCheckpoint>,
    /// Entities are shared with `action_checkpoint`; write only through `entity_mut`.
    entities: IndexMap<i64, Arc<HsEntity>>,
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
    hero_emitted: IndexSet<i64>,
    local_player_id: i64,
    mulligan_phase: bool,
    setup_phase: bool,
    last_turn: i64,
    current_player_id: i64,
    play_stack: Vec<PlayFrame>,
    /// Payment observation clock; delayed outer Zones must not replace newer payments.
    two_mana_payment_order: u64,
    /// Real payer -> latest published or consumed payment (order, PLAY sequence, pending cancel).
    /// Provisional totals stay on their frame; a pre-Zone 2 -> 3 cannot hide an older payment.
    last_two_mana_payment: IndexMap<i64, (u64, i64, bool)>,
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
    /// 本局经客户端内重连快照接续（`CREATE_GAME` 定夺为 reconnect）。只供不记战绩诊断用。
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
    /// DAMAGE 元数据的实际伤害量、后续目标数、整包是否只列了一个目标；跨轮询批次保留。
    pending_damage_meta: Option<(i64, i64, bool)>,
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
    /// 陷害的选择结果在 head 后下一行到达；选项副本用 LINKED_ENTITY 指向实际库牌。
    chosen_deck_top: bool,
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
        self.out.push(ev);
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

    fn dispatch_line(&mut self, raw: &str) {
        // BOM 容错：解码出口（logWatcher）已统一剥除，这里兜底防止首行被行首锚定丢掉
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let Some((log_time, rest)) = super::time::split_log_line(raw) else {
            return;
        };
        // 快速路径：PowerTaskList 行约占一半，只解析 GameState 一路。
        // 它唯一的作用是「换了通道」——待定的 CREATE_GAME 块由此收口，其余直接丢弃
        if rest.starts_with("PowerTaskList.") {
            if self.pending_create_game.is_some() {
                self.settle_pending_create_game();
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
        if rest.starts_with("GameState.DebugPrintEntitiesChosen()") {
            self.handle_entities_chosen(rest);
        }
    }

    /* -------------------------------------------------- 发现 / 三选 */

    fn handle_entity_choices(&mut self, rest: &str) {
        if let Some(head) = RE_CHOICES_HEAD.captures(rest) {
            self.chosen_deck_top = false;
            // 新 head 到达时不得 flush 重发旧快照（跨轮询批次会短暂显示上一轮选项）。
            // 有进行中的选择则先发清除，再开始积累新候选；单批次 head+候选路径不受影响。
            if let Some(prev) = self.pending_discover.take() {
                self.emit(PowerEvent::DiscoverEnd {
                    choice_id: Some(prev.id),
                });
            }
            let pid = self.resolve_player_ref(head[2].trim());
            self.pending_discover = Some(PendingDiscover {
                id: js_parse_int(&head[1]).unwrap_or(0),
                player_id: if pid != 0 { Some(pid) } else { None },
                choice_type: head[3].to_owned(),
                source_card_id: None,
                source_entity_id: None,
                cards: Vec::new(),
            });
            return;
        }
        if self.pending_discover.is_none() {
            return;
        }
        if let Some(src) = RE_CHOICES_SOURCE.captures(rest) {
            let raw_ref = &src[1];
            let entity = self.resolve_ref(raw_ref);
            let card_m = RE_REF_BRACKET_CARD
                .captures(raw_ref)
                .map(|c| c[1].to_owned())
                .filter(|c| !c.is_empty());
            let entity_card = entity
                .map(|id| self.card_id_of(id))
                .filter(|c| !c.is_empty());
            if let Some(d) = self.pending_discover.as_mut() {
                if let Some(id) = entity {
                    d.source_entity_id = Some(id);
                }
                if let Some(c) = card_m {
                    d.source_card_id = Some(c);
                } else if let Some(c) = entity_card {
                    d.source_card_id = Some(c);
                }
            }
            return;
        }
        if let Some(ent) = RE_CHOICES_ENTITY.captures(rest) {
            let raw_ref = &ent[2];
            let entity = self.resolve_ref(raw_ref);
            let card_m = RE_REF_BRACKET_CARD
                .captures(raw_ref)
                .map(|c| c[1].to_owned())
                .filter(|c| !c.is_empty());
            let card_id = card_m
                .or_else(|| {
                    entity
                        .map(|id| self.card_id_of(id))
                        .filter(|c| !c.is_empty())
                })
                .unwrap_or_default();
            let entity_id = entity.unwrap_or(0);
            if entity_id != 0 && !card_id.is_empty() {
                if let Some(d) = self.pending_discover.as_mut() {
                    d.cards.push(DiscoverChoice { entity_id, card_id });
                }
            }
            self.emit_discover_snapshot();
        }
    }

    fn handle_entities_chosen(&mut self, rest: &str) {
        if let Some(head) = RE_CHOSEN_HEAD.captures(rest) {
            let choice_id = js_parse_int(&head[1]).unwrap_or(0);
            self.chosen_deck_top = self.pending_discover.as_ref().is_some_and(|d| {
                d.id == choice_id && d.source_card_id.as_deref() == Some("CAP_403")
            });
            if self
                .pending_discover
                .as_ref()
                .is_some_and(|d| d.id == choice_id)
            {
                self.flush_discover();
            }
            self.emit(PowerEvent::DiscoverEnd {
                choice_id: Some(choice_id),
            });
        } else if self.chosen_deck_top {
            if let Some(ent) = RE_CHOSEN_ENTITY.captures(rest) {
                self.chosen_deck_top = false;
                if let Some(copy) = self.resolve_ref(&ent[1]) {
                    let original = self.tag_int(copy, "LINKED_ENTITY");
                    if original > 0 && self.tag_of(original, "ZONE") == Some("DECK") {
                        let card_id = self.card_id_of(copy);
                        self.emit(PowerEvent::DeckEdge {
                            entity_id: original,
                            controller: self.controller_of(original),
                            card_id,
                            edge: hm_contract::types::DeckPositionNamed::Top,
                        });
                    }
                }
            }
        }
    }

    fn emit_deck_effect_edge(&mut self, id: i64) {
        // 小鬼马仔的两个小鬼奶奶逐个创建、后揭示，均没有 ZONE_POSITION。
        // 只在该亡语块内确认置底；普通揭示与后续洗牌后的再次 SHOW 不提供顺序。
        if self.tag_of(id, "ZONE") == Some("DECK")
            && self.card_id_str(id) == "JAIL_399t1"
            && self
                .play_stack
                .iter()
                .rev()
                .any(|b| b.block_type == "TRIGGER" && self.card_id_str(b.entity_id) == "JAIL_399")
        {
            self.emit(PowerEvent::DeckEdge {
                entity_id: id,
                controller: self.controller_of(id),
                card_id: self.card_id_of(id),
                edge: hm_contract::types::DeckPositionNamed::Bottom,
            });
        }
    }

    fn handle_deck_shuffle(&mut self, t: &str) -> bool {
        let Some(raw) = t.strip_prefix("SHUFFLE_DECK PlayerID=") else {
            return false;
        };
        self.close_pending();
        if let Some(player_id) = js_parse_int(raw).filter(|pid| *pid > 0) {
            self.emit(PowerEvent::DeckShuffled { player_id });
        }
        true
    }

    fn emit_discover_snapshot(&mut self) {
        let Some(d) = self.pending_discover.as_ref() else {
            return;
        };
        if !d.choice_type.eq_ignore_ascii_case("GENERAL") || d.cards.is_empty() {
            return;
        }
        let ev = PowerEvent::Discover {
            choice_id: d.id,
            player_id: d.player_id.filter(|v| *v != 0),
            source_card_id: d.source_card_id.clone().filter(|s| !s.is_empty()),
            source_entity_id: d.source_entity_id.filter(|v| *v != 0),
            cards: d.cards.clone(),
        };
        self.emit(ev);
    }

    fn flush_discover(&mut self) {
        self.emit_discover_snapshot();
        self.pending_discover = None;
    }

    /* -------------------------------------------------- CREATE_GAME 定夺 */

    /// 定夺缓存的 `CREATE_GAME`。快照头部 `GameEntity` 的 STEP 已进入 `MAIN_*` / `FINAL_*`
    /// 说明这局早就开打了——同一局的重连快照，而不是新对局：标 `reconnect` 让 Tracker 走
    /// 快照恢复而不是 `resetAfterGame`，并打开 `synthesized_snapshot_active`，使随后整副牌库 /
    /// 整手牌的 `CREATED→DECK/HAND` 按「快照对齐」而不是对局中「获得」处理。
    ///
    /// 解析器是否 `running` 不参与判定：客户端内重连（running）与「先回主界面再重连」
    /// （tracker 离场时已 reset，running=false）走同一条路，由 Tracker 按自己是否仍在局内分流。
    fn settle_pending_create_game(&mut self) {
        let Some(pending) = self.pending_create_game.take() else {
            return;
        };
        let step = step_of_snapshot_head(&pending.lines);
        let reconnect = is_in_game_step(&step);
        self.reset_game();
        self.running = true;
        self.synthesized_snapshot_active = reconnect;
        self.resumed_from_snapshot = reconnect;
        self.live_definitions = !reconnect;
        self.emit(PowerEvent::GameStart {
            synthesized: None,
            reconnect: if reconnect { Some(true) } else { None },
            log_time: pending.log_time.clone().filter(|s| !s.is_empty()),
        });
        for line in &pending.lines {
            self.handle_power(line, pending.log_time.as_deref());
        }
    }

    /* -------------------------------------------------- 玩家引用 */

    /// 玩家引用 → playerId。名字匹配必须精确：子串匹配会把 `Bob#1` 的发现事件
    /// 归给 `Bob#12`。先按完整 BattleTag 全等，引用不带 `#` 时再按去掉 `#id` 的全名全等。
    /// 数字引用：`[… player=N]` 的 `player=` 是 PlayerID，`id=N` 与裸数字是 EntityID。
    fn resolve_player_ref(&self, r: &str) -> i64 {
        let name = r.trim();
        if !name.is_empty() {
            for p in self.players.values() {
                if p.name.as_deref() == Some(name) {
                    return p.player_id;
                }
            }
            if !name.contains('#') {
                let mut matches = self.players.values().filter(|p| {
                    p.name
                        .as_deref()
                        .is_some_and(|pn| pn.rsplit_once('#').map_or(pn, |(base, _)| base) == name)
                });
                if let Some(p) = matches.next() {
                    return if matches.next().is_none() {
                        p.player_id
                    } else {
                        0
                    };
                }
            }
        }
        // player= is a PlayerID, whereas id= is an EntityID. Entity 2 is
        // commonly player 1: interpreting player=2 as entity 2 swaps owners.
        if let Some(caps) = RE_PLAYER_REF_PLAYER.captures(r) {
            let pid = js_parse_int(&caps[1]).unwrap_or(0);
            return if self.players.contains_key(&pid) {
                pid
            } else {
                0
            };
        }
        if let Some(caps) = RE_REF_BRACKET_ID.captures(r) {
            let eid = js_parse_int(&caps[1]).unwrap_or(0);
            return self.player_id_of_entity(eid);
        }
        // 裸数字是 EntityID（与 PLAYSTATE 的 `handle_play_state`、`ref_entity_id` 同口径）：是玩家
        // 实体就取其 PlayerID，GameEntity / 非玩家实体 / 未知 id 为 0。
        if RE_ALL_DIGITS.is_match(name) {
            return js_parse_int(name).map_or(0, |eid| self.player_id_of_entity(eid));
        }
        0
    }

    /// 实体的「控制者」：玩家实体取其 PlayerID，其余取 CONTROLLER 标签（GameEntity / 未知为 0）。
    fn controller_of(&self, entity_id: i64) -> i64 {
        let pid = self.player_id_of_entity(entity_id);
        if pid != 0 {
            return pid;
        }
        if entity_id == self.game_entity_id {
            return 0;
        }
        self.tag_int(entity_id, "CONTROLLER")
    }

    fn player_id_of_entity(&self, entity_id: i64) -> i64 {
        for p in self.players.values() {
            if p.entity_id == entity_id {
                return p.player_id;
            }
        }
        0
    }

    /// 把尚未落名的非本地玩家认领为 `name`，返回 `(playerId, entityId)`。
    /// 歧义（0 或 ≥2 个候选）不认领。哨兵名 `UNKNOWN HUMAN PLAYER` 只解析、不写入 name，
    /// 以免挡住随后的真实 BattleTag。
    fn claim_unnamed_opponent(&mut self, name: &str) -> Option<(i64, i64)> {
        let mut candidates: Vec<i64> = Vec::new();
        for p in self.players.values() {
            if p.name.is_some() || p.entity_id == 0 {
                continue;
            }
            if self.local_player_id != 0 && p.player_id == self.local_player_id {
                continue;
            }
            candidates.push(p.player_id);
        }
        if candidates.len() != 1 {
            return None;
        }
        let pid = candidates[0];
        let slot = self.players.get_mut(&pid)?;
        if !name.is_empty() && name != UNKNOWN_PLAYER {
            slot.name = Some(name.to_owned());
        }
        Some((slot.player_id, slot.entity_id))
    }

    /* -------------------------------------------------- 实体表 */

    fn ensure_entity(&mut self, id: i64) {
        self.origin_entity_high_water = self.origin_entity_high_water.max(id);
        self.entities.entry(id).or_default();
    }

    fn entity_mut(&mut self, id: i64) -> Option<&mut HsEntity> {
        self.entities.get_mut(&id).map(Arc::make_mut)
    }

    fn card_id_str(&self, id: i64) -> &str {
        self.entities.get(&id).map_or("", |e| e.card_id.as_str())
    }

    fn card_id_of(&self, id: i64) -> String {
        self.card_id_str(id).to_owned()
    }

    fn tag_of(&self, id: i64, tag: &str) -> Option<&str> {
        self.entities.get(&id)?.tags.get(tag).map(String::as_str)
    }

    /// 标签值按有界十进制前缀取整；缺省或解析失败时返回零。
    fn tag_int(&self, id: i64, tag: &str) -> i64 {
        self.tag_of(id, tag).map_or(0, int_or_zero)
    }

    /// `e.tags.get(tag) ?? ''`
    fn tag_str(&self, id: i64, tag: &str) -> String {
        self.tag_of(id, tag).unwrap_or("").to_owned()
    }

    /// `e.tags.get(tag) || undefined`（空串按缺省）
    fn tag_opt(&self, id: i64, tag: &str) -> Option<String> {
        self.tag_of(id, tag)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    /// 实体引用可能是：数字 id、`[entityName=… id=… cardId=… player=…]`、`GameEntity`、玩家名。
    /// 只读实体引用里的实体 id（数字或 `[… id=N …]`），不像 [`Self::resolve_ref`] 那样回写。
    fn ref_entity_id(reference: &str) -> Option<i64> {
        let r = reference.trim();
        if RE_ALL_DIGITS.is_match(r) {
            return js_parse_int(r);
        }
        r.starts_with('[')
            .then(|| RE_REF_BRACKET_ID.captures(r))
            .flatten()
            .and_then(|m| js_parse_int(&m[1]))
    }

    fn resolve_ref(&mut self, reference: &str) -> Option<i64> {
        let r = reference.trim();
        if RE_ALL_DIGITS.is_match(r) {
            let id = js_parse_int(r)?;
            self.ensure_entity(id);
            return Some(id);
        }
        if r.starts_with('[') {
            let im = RE_REF_BRACKET_ID.captures(r)?;
            let id = js_parse_int(&im[1]).unwrap_or(0);
            self.ensure_entity(id);
            if let Some(cm) = RE_REF_BRACKET_CARD.captures(r) {
                let card = &cm[1];
                if !card.is_empty() && self.card_id_str(id).is_empty() {
                    if let Some(e) = self.entity_mut(id) {
                        e.card_id = card.to_owned();
                    }
                }
            }
            let mut count_changed = false;
            if let Some(pm) = RE_REF_BRACKET_PLAYER.captures(r) {
                if self.tag_of(id, "CONTROLLER").is_none() {
                    count_changed |= self.set_tag_tracked(id, "CONTROLLER", &pm[1]).1;
                }
            }
            if let Some(zm) = RE_REF_BRACKET_ZONE.captures(r) {
                if self.tag_of(id, "ZONE").is_none() {
                    count_changed |= self.set_tag_tracked(id, "ZONE", &zm[1]).1;
                }
            }
            if count_changed {
                if let Some(definition) = self.pending_entity.as_mut().filter(|d| d.id == id) {
                    definition.count_dirty = true;
                } else {
                    self.emit_counts();
                }
            }
            return Some(id);
        }
        if r == "GameEntity" {
            if self.game_entity_id == 0 {
                return None;
            }
            let id = self.game_entity_id;
            self.ensure_entity(id);
            return Some(id);
        }
        for p in self.players.values() {
            if p.name.as_deref() == Some(r) {
                let eid = p.entity_id;
                self.ensure_entity(eid);
                return Some(eid);
            }
        }
        // 对手 BattleTag 尚未写入 / GameInfo 对 UNKNOWN HUMAN PLAYER 不落 name：
        // CURRENT_PLAYER 仍会用该字符串引用玩家实体。唯一无名非本地槽可认领。
        if let Some((_, eid)) = self.claim_unnamed_opponent(r) {
            if eid != 0 {
                self.ensure_entity(eid);
                return Some(eid);
            }
        }
        // 战棋：酒馆座位每场战斗改名，解析不到的名字就是那个唯一的非本地玩家实体
        if let Some(eid) = self.bg_seat_entity_for_alias(r) {
            self.ensure_entity(eid);
            return Some(eid);
        }
        None
    }

    /// 本地玩家的交手对手（大厅 id）；本地玩家未解析时为 0。
    fn bg_next_opp_pid(&self) -> i64 {
        self.bg_next_opp_by_pid
            .get(&self.local_player_id)
            .copied()
            .unwrap_or(0)
    }

    /// 战棋酒馆座位：本地玩家已知时，唯一一个非本地玩家槽的实体 id。
    fn bg_seat_entity(&self) -> Option<i64> {
        if !self.is_bg() || self.local_player_id == 0 {
            return None;
        }
        let mut seats = self
            .players
            .values()
            .filter(|p| p.player_id != self.local_player_id && p.entity_id != 0);
        let seat = seats.next()?;
        seats.next().is_none().then_some(seat.entity_id)
    }

    /// 解析不到的玩家名 → 酒馆座位，并按回合给别名认领主人。
    fn bg_seat_entity_for_alias(&mut self, name: &str) -> Option<i64> {
        if name.is_empty() || name == "GameEntity" || name.starts_with('[') {
            return None;
        }
        let eid = self.bg_seat_entity()?;
        if !self.bg_seat_alias_owner.contains_key(name) {
            let in_combat = self.last_turn > 0 && self.last_turn % 2 == 0;
            let owner = if in_combat && self.bg_seat_named_turn != self.last_turn {
                self.bg_next_opp_pid()
            } else {
                0
            };
            self.bg_seat_alias_owner.insert(name.to_owned(), owner);
            if owner > 0 {
                self.bg_seat_named_turn = self.last_turn;
                self.emit(PowerEvent::PlayerName {
                    player_id: owner,
                    name: name.to_owned(),
                });
            }
        }
        Some(eid)
    }

    /// `BACON_CURRENT_COMBAT_PLAYER_ID` 落在改名后的酒馆座位上：该名字就是这名出战者的
    /// BattleTag（hsbgtracker 同口径；Duo 里接力上场的对手队友也靠它认名）。
    fn note_bg_combat_player_alias(&mut self, reference: &str, value: &str) {
        let name = reference.trim();
        let pid = js_parse_int(value).unwrap_or(0);
        if pid <= 0 || !self.bg_seat_alias_owner.contains_key(name) {
            return;
        }
        if self.bg_seat_alias_owner.get(name) == Some(&pid) {
            return;
        }
        self.bg_seat_alias_owner.insert(name.to_owned(), pid);
        self.bg_seat_named_turn = self.last_turn;
        self.emit(PowerEvent::PlayerName {
            player_id: pid,
            name: name.to_owned(),
        });
    }

    /* -------------------------------------------------- counts 增量缓存 */

    /// 实体对 counts 的贡献（HAND/DECK 区、CARDTYPE 非 PLAYER/GAME/ENCHANTMENT、
    /// CONTROLLER>0），不可计数返回 `None`。判定口径与旧版 `emitCounts` 全表扫描一致。
    fn count_slot(&self, id: i64) -> Option<(&'static str, i64)> {
        let zone = match self.tag_of(id, "ZONE")? {
            "HAND" => "HAND",
            "DECK" => "DECK",
            _ => return None,
        };
        if let Some(t) = self.tag_of(id, "CARDTYPE") {
            if t == "PLAYER" || t == "GAME" || t == "ENCHANTMENT" {
                return None;
            }
        }
        let controller = self.tag_int(id, "CONTROLLER");
        if controller == 0 {
            return None;
        }
        Some((zone, controller))
    }

    /// 实体标签的唯一写入口（`apply_tag` 顶部 + `resolve_ref` 的 bracket 补写都走这里），返回写入前的值
    /// 与 counts 是否变了。ZONE/CONTROLLER/CARDTYPE 影响 counts：写入前后计算贡献差并增量维护缓存，
    /// 与事件是否发出无关（定义块延迟区移动 / 静默创建块不影响计数的即时正确性）。
    fn set_tag_tracked(&mut self, id: i64, tag: &str, value: &str) -> (Option<String>, bool) {
        if tag != "ZONE" && tag != "CONTROLLER" && tag != "CARDTYPE" {
            return (self.write_tag(id, tag, value), false);
        }
        if tag == "ZONE" {
            if is_terminal_zone(value) {
                self.terminal_since.insert(id, self.last_turn);
            } else {
                self.terminal_since.shift_remove(&id);
            }
        }
        let before = self.count_slot(id);
        let old = self.write_tag(id, tag, value);
        let after = self.count_slot(id);
        if before == after {
            return (old, false);
        }
        if let Some((zone, controller)) = before {
            self.bump_count(zone, controller, -1);
        }
        if let Some((zone, controller)) = after {
            self.bump_count(zone, controller, 1);
        }
        (old, true)
    }

    /// 重复写同值不复制与动作检查点共享的实体。返回写入前的值。
    fn write_tag(&mut self, id: i64, tag: &str, value: &str) -> Option<String> {
        if self.tag_of(id, tag) == Some(value) {
            return Some(value.to_owned());
        }
        let tags = &mut self.entity_mut(id)?.tags;
        match tags.get_mut(tag) {
            Some(slot) => Some(std::mem::replace(slot, value.to_owned())),
            None => tags.insert(tag.to_owned(), value.to_owned()),
        }
    }

    fn bump_count(&mut self, zone: &str, controller: i64, delta: i64) {
        let map = if zone == "HAND" {
            &mut self.hand_count
        } else {
            &mut self.deck_count
        };
        let next = map.get(&controller).copied().unwrap_or(0) + delta;
        if next > 0 {
            map.insert(controller, next);
        } else {
            map.shift_remove(&controller);
        }
    }

    fn emit_counts(&mut self) {
        // 直接从增量缓存组装：玩家键恒为 0 兜底，非玩家 controller 仅在有牌时出现，
        // 与旧版全表扫描的键集合 / 数值恒等
        let side = |counts: &IndexMap<i64, i64>| -> IndexMap<i64, i64> {
            let mut side: IndexMap<i64, i64> =
                self.players.values().map(|p| (p.player_id, 0)).collect();
            side.extend(counts.iter().map(|(c, n)| (*c, *n)));
            side
        };
        let counts = (side(&self.hand_count), side(&self.deck_count));
        // 值未变不发：每次区变都会走到这里，绝大多数只动一侧计数
        if self.last_counts.as_ref() == Some(&counts) {
            return;
        }
        let keyed = |side: &IndexMap<i64, i64>| -> IndexMap<String, i64> {
            side.iter().map(|(c, n)| (c.to_string(), *n)).collect()
        };
        let (hand, deck) = (keyed(&counts.0), keyed(&counts.1));
        self.last_counts = Some(counts);
        self.emit(PowerEvent::Counts { hand, deck });
    }

    /* -------------------------------------------------- 实体回收 */

    /// 局内实体表只在 `reset_game` 清空；长局（战棋）数万实体 × 十余标签可堆到 ~20 MB。
    /// 顶层 `BLOCK_END` 且实体数超软上限时，回收已进 GRAVEYARD/REMOVEDFROMGAME 至少
    /// [`ENTITY_RECYCLE_TURN_GRACE`] 回合、且未被 `play_stack` / 定义块 / 玩家槽 / 英雄槽引用的实体。
    /// 被回收的 id 若再被 `[ ]` 引用，`resolve_ref` 会按引用携带的 cardId/zone/player 重建。
    fn recycle_terminal_entities(&mut self) {
        if self.entities.len() <= ENTITY_SOFT_CAP || self.terminal_since.is_empty() {
            return;
        }
        let mut referenced: HashSet<i64> = HashSet::new();
        for b in &self.play_stack {
            referenced.insert(b.entity_id);
            if let Some(t) = b.target_entity_id {
                if t != 0 {
                    referenced.insert(t);
                }
            }
        }
        if let Some(definition) = &self.pending_entity {
            referenced.insert(definition.id);
        }
        for pending in &self.pending_play_zones {
            referenced.insert(pending.entity_id);
        }
        for p in self.players.values() {
            referenced.insert(p.entity_id);
        }
        let mut doomed: Vec<i64> = Vec::new();
        let mut revived: Vec<i64> = Vec::new();
        for (id, since) in &self.terminal_since {
            if self.last_turn - *since < ENTITY_RECYCLE_TURN_GRACE {
                continue;
            }
            if referenced.contains(id)
                || self.hero_wanted.contains_key(id)
                || *id == self.game_entity_id
            {
                continue;
            }
            if let Some(e) = self.entities.get(id) {
                if !is_terminal_zone(e.tags.get("ZONE").map_or("", String::as_str)) {
                    revived.push(*id);
                    continue;
                }
            }
            doomed.push(*id);
        }
        for id in revived {
            self.terminal_since.shift_remove(&id);
        }
        if doomed.is_empty() {
            return;
        }
        let doomed_set: HashSet<i64> = doomed.iter().copied().collect();
        self.freeze_creator_card_ids(&doomed_set);
        self.entities.retain(|id, _| !doomed_set.contains(id));
        self.terminal_since.retain(|id, _| !doomed_set.contains(id));
    }

    /// 回收前把 CREATOR→cardId 固化进引用方的实体快照。CREATOR 存的是创建者实体 id，
    /// 创建者被回收后按 id 查 cardId 只能得 `undefined`，衍生牌就此丢掉「由 X 生成」。
    fn freeze_creator_card_ids(&mut self, doomed: &HashSet<i64>) {
        let mut writes: Vec<(i64, String)> = Vec::new();
        for (id, e) in &self.entities {
            if e.tags.contains_key(CREATOR_CARDID_TAG) {
                continue;
            }
            let creator_eid = e.tags.get("CREATOR").map_or(0, |v| int_or_zero(v));
            if creator_eid == 0 || !doomed.contains(&creator_eid) {
                continue;
            }
            if let Some(creator) = self.entities.get(&creator_eid) {
                if !creator.card_id.is_empty() {
                    writes.push((*id, creator.card_id.clone()));
                }
            }
        }
        for (id, card_id) in writes {
            if let Some(e) = self.entity_mut(id) {
                e.tags.insert(CREATOR_CARDID_TAG.to_owned(), card_id);
            }
        }
    }

    /// 创建者的 cardId：优先回收前固化下来的快照，其次按实体 id 现查。
    fn creator_card_id_of(&self, id: i64) -> Option<String> {
        if let Some(frozen) = self.tag_opt(id, CREATOR_CARDID_TAG) {
            return Some(frozen);
        }
        let creator_eid = self.tag_int(id, "CREATOR");
        if creator_eid == 0 {
            return None;
        }
        let card = self.card_id_of(creator_eid);
        if card.is_empty() {
            None
        } else {
            Some(card)
        }
    }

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
                    self.apply_tag(def_id, &m[1], &m[2], is_create, log_time);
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
                self.close_pending();
                let id = js_parse_int(&m[1]).unwrap_or(0);
                let new_card = &m[2];
                let prior = self.entities.get(&id);
                let prior_zone_missing = prior.is_none_or(|e| !e.tags.contains_key("ZONE"));
                let had_prior = prior.is_some();
                let origin_fresh = !had_prior && id > self.origin_entity_high_water;
                self.ensure_entity(id);
                // 重连快照重放会对已知实体再次 Creating：ZONE 相同视为快照对齐（不发 zone 事件），
                // ZONE 不同走 pendingZone、按 TAG_CHANGE 语义只发一次；
                // 此前身份未知的实体经快照携带 cardId 揭示时补发 reveal
                let revealed =
                    had_prior && !new_card.is_empty() && self.card_id_str(id) != new_card;
                let zero_fill = self.live_definitions && !new_card.is_empty();
                if !new_card.is_empty() {
                    if let Some(e) = self.entity_mut(id) {
                        e.card_id = new_card.to_owned();
                    }
                }
                self.pending_entity = Some(PendingEntityDefinition {
                    id,
                    is_create: prior_zone_missing,
                    origin_fresh,
                    synthesized_snapshot: self.synthesized_snapshot_active,
                    revealed,
                    zero_fill,
                    ..Default::default()
                });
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
                self.open_entity_update(
                    strip_entity_prefix(&m[1]),
                    &m[2],
                    changes_identity,
                    !transforming,
                );
                return;
            }
        } else if t.starts_with("HIDE_ENTITY") {
            if let Some(m) = RE_HIDE.captures(t) {
                self.close_pending();
                if let Some(id) = self.resolve_ref(&m[1]) {
                    self.apply_tag(id, &m[2], &m[3], false, log_time);
                }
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
                    if tag == "BACON_CURRENT_COMBAT_PLAYER_ID" && Some(id) == self.bg_seat_entity()
                    {
                        self.note_bg_combat_player_alias(reference, value);
                    }
                    self.apply_tag(id, tag, value, false, log_time);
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

    /// `FULL_ENTITY - Updating` / `SHOW_ENTITY` / `CHANGE_ENTITY` / `TRANSFORMING_ENTITY` 的头行：
    /// 按新 cardId 改写身份并开一个定义块。`TRANSFORMING_ENTITY` 不算完整定义（`full = false`）。
    fn open_entity_update(
        &mut self,
        reference: &str,
        new_card: &str,
        changes_identity: bool,
        full: bool,
    ) {
        self.close_pending();
        let Some(id) = self.resolve_ref(reference) else {
            return;
        };
        let revealed = !new_card.is_empty() && self.card_id_str(id) != new_card;
        if revealed && !self.is_bg() {
            // 本实体挂起的打出以旧身份入场：Zone 与旧身份的揭示必须先于新身份发出
            self.flush_pending_play_zone_for(id);
        }
        let entity = if changes_identity || revealed {
            self.entity_mut(id)
        } else {
            None
        };
        if let Some(e) = entity {
            e.origin.identity_changed |= changes_identity;
            if revealed {
                e.card_id = new_card.to_owned();
                if changes_identity {
                    for tag in CRAFTABLE_HALF_TAGS {
                        e.tags.shift_remove(tag);
                    }
                }
            }
        }
        self.pending_entity = Some(PendingEntityDefinition {
            id,
            revealed,
            identity_changed: revealed && changes_identity,
            synthesized_snapshot: self.synthesized_snapshot_active,
            live_deck_reveal: !new_card.is_empty()
                && !self.setup_phase
                && !self.mulligan_phase
                && !self.synthesized_snapshot_active,
            zero_fill: full && self.live_definitions && !new_card.is_empty(),
            ..Default::default()
        });
    }

    /// 深度上限：损坏日志漏 BLOCK_END 时丢最老的帧，栈不得无界增长。被丢的 PLAY 再也封不了口：
    /// 它挂起的入场趁帧还在栈里发出（块上下文仍带 being_played 与目标句柄），随后句柄按未知封口。
    fn evict_oldest_frame(&mut self) {
        let Some(oldest) = self.play_stack.first() else {
            return;
        };
        if oldest.block_type == "PLAY" {
            let seq = oldest.seq;
            if let Some(at) = self
                .pending_play_zones
                .iter()
                .position(|p| p.block_seq == seq)
            {
                let pending = self.pending_play_zones.remove(at);
                self.emit_pending_play_zone(Some(pending));
            }
        }
        self.play_stack.remove(0).play_target.abandon();
    }

    /// `BLOCK_START`：入栈；顶层动作的检查点 / 回溯恢复、PLAY 目标、奥秘触发与攻击事件。
    fn handle_block_start(&mut self, t: &str, block_type: &str, actor_ref: &str) {
        self.close_pending();
        self.pending_damage_meta = None;
        self.damage_meta_targets.clear();
        self.synthesized_snapshot_active = false;
        if block_type == "GAME_RESET" {
            self.live_definitions = false;
        }
        let actor = self.resolve_ref(actor_ref);
        if self.play_stack.len() >= MAX_PLAY_STACK {
            self.evict_oldest_frame();
        }
        self.block_seq += 1;
        if self.play_stack.is_empty() && !self.is_bg() {
            if let Some(actor) = actor.filter(|id| *id > 0) {
                match block_type {
                    "PLAY" => self.checkpoint_action(actor, self.block_seq),
                    "GAME_RESET" => self.restore_action(actor),
                    _ => {}
                }
            }
        }
        let actor_controller = actor.map_or(0, |id| self.controller_of(id));
        let play_target_id = (block_type == "PLAY")
            .then(|| RE_BLOCK_TARGET.captures(t))
            .flatten()
            .and_then(|m| {
                if m[1].trim() == "0" {
                    Some(0)
                } else {
                    self.resolve_ref(&m[1])
                }
            });
        let play_target = play_target_id
            .map(|id| self.observe_play_target(id))
            .unwrap_or_default();
        let secret_trigger = self.secret_trigger_card(t, block_type, actor);
        self.play_stack.push(PlayFrame {
            block_type: block_type.to_owned(),
            entity_id: actor.unwrap_or(0),
            target_entity_id: play_target_id.or_else(|| Self::power_block_target(t, block_type)),
            play_target: crate::events::PlayTargetObservation::pending(play_target),
            play_target_conflicted: false,
            seq: self.block_seq,
            actor_controller,
            payment: None,
            first_zone_payment: None,
            payment_cancelled: false,
            payment_published: false,
            payment_order: None,
            secret_trigger,
            secret_identity_changed: false,
        });
        self.emit_secret_trigger(false);
        // 回溯撤销最近一个动作的块：边界事件先发，块内的逆向区移动带 in_game_reset
        if block_type == "GAME_RESET" {
            self.emit(PowerEvent::Rewind {
                source: "GAME_RESET".to_owned(),
            });
        }
        if let Some(trigger_id) = actor.filter(|id| {
            block_type == "TRIGGER"
                && self.tag_of(*id, "ZONE") == Some("SECRET")
                && !self.is_quest_entity(*id)
        }) {
            self.mark_plays_answered_by_secret(trigger_id);
        }
        if let Some(actor_id) = actor.filter(|_| block_type == "ATTACK") {
            self.emit_attack(t, actor_id);
        }
    }

    /// POWER 块 `BLOCK_START` 的 `Target=` 实体 id。只读引用里的 id，
    /// 不像 PLAY 那样经 `resolve_ref` 回写实体表：每局几百个 POWER 块，回写引用里的区 / 控制者会
    /// 多发 counts。`Target=0` / 缺省 / 不是 POWER 块 → `None`。
    fn power_block_target(t: &str, block_type: &str) -> Option<i64> {
        if block_type != "POWER" {
            return None;
        }
        RE_BLOCK_TARGET
            .captures(t)
            .and_then(|m| Self::ref_entity_id(&m[1]))
            .filter(|id| *id > 0)
    }

    /// 明确的奥秘 TRIGGER（`TriggerKeyword=SECRET`，构筑、非回溯块）的奥秘卡号；身份未公开时为空串。
    fn secret_trigger_card(&self, t: &str, block_type: &str, actor: Option<i64>) -> Option<String> {
        let actor = actor.filter(|id| {
            *id > 0
                && !self.is_quest_entity(*id)
                && self.tag_of(*id, "CARDTYPE") != Some("ENCHANTMENT")
        })?;
        (block_type == "TRIGGER"
            && t.split_ascii_whitespace()
                .any(|s| s == "TriggerKeyword=SECRET")
            && !self.is_bg()
            && !self.play_stack.iter().any(|f| f.block_type == "GAME_RESET"))
        .then(|| self.card_id_of(actor))
    }

    /// 挂起到 BLOCK_END 的打出区移动遇到块内嵌套的奥秘 TRIGGER（法术反制等）：给挂起的打出打标记，
    /// tracker 据此不按「已施放」排除其它奥秘。只认「打出方的对手」的奥秘：
    /// 任务 / 支线任务 / 任务线也住在 SECRET 区，打出方自己的任务在自己的 PLAY 块里推进不是「奥秘响应了这次打出」。
    fn mark_plays_answered_by_secret(&mut self, trigger_id: i64) {
        let trigger_ctrl = self.tag_int(trigger_id, "CONTROLLER");
        let play_ctrls: Vec<i64> = self
            .pending_play_zones
            .iter()
            .map(|pz| {
                pz.from_controller
                    .unwrap_or_else(|| self.tag_int(pz.entity_id, "CONTROLLER"))
            })
            .collect();
        for (pz, play_ctrl) in self.pending_play_zones.iter_mut().zip(play_ctrls) {
            // 控制者未知（0）时按旧口径保守打标记：少排除不会错排
            if trigger_ctrl == 0 || play_ctrl == 0 || trigger_ctrl != play_ctrl {
                pz.secret_triggered_in_play = true;
            }
        }
    }

    /// ATTACK 块：记下伤害目标并发出攻击事件。
    fn emit_attack(&mut self, t: &str, actor_id: i64) {
        let target = RE_BLOCK_TARGET
            .captures(t)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
            .filter(|s| *s != "0")
            .and_then(|r| self.resolve_ref(r));
        let attacker_controller = self.tag_int(actor_id, "CONTROLLER");
        let attacker_is_hero = self
            .entities
            .get(&actor_id)
            .is_some_and(|e| entity_is_hero(&e.card_id, &e.tags));
        let Some(target_id) = target else {
            // 战棋的攻击块恒 `Target=0`（真实日志 2019 / 2022 / 2024 全部如此）：
            // 只发攻击者，供战斗阶段首攻冻结阵容
            if self.is_bg() {
                self.emit(PowerEvent::Attack {
                    attacker_controller,
                    attacker_is_hero,
                    target_controller: 0,
                    target_is_hero: false,
                    target_has_divine_shield: None,
                });
            }
            return;
        };
        if let Some(frame) = self.play_stack.last_mut() {
            frame.target_entity_id = Some(target_id);
        }
        let (target_is_hero, target_has_divine_shield) =
            self.entities.get(&target_id).map_or((false, None), |e| {
                (
                    entity_is_hero(&e.card_id, &e.tags),
                    // 仅当目标经过完整定义（有 CARDTYPE 标签）才下结论：
                    // bracket 引用会补写 CONTROLLER/ZONE，tags 非空不能证明信息完整
                    e.tags
                        .contains_key("CARDTYPE")
                        .then(|| e.tags.get("DIVINE_SHIELD").map(String::as_str) == Some("1")),
                )
            });
        self.emit(PowerEvent::Attack {
            attacker_controller,
            attacker_is_hero,
            target_controller: self.tag_int(target_id, "CONTROLLER"),
            target_is_hero,
            target_has_divine_shield,
        });
    }

    /// `BLOCK_END`：PLAY 封口目标观测（含是否被反制）、发出本块挂起的打出区移动，再出栈。
    fn handle_block_end(&mut self) {
        self.close_pending();
        self.emit_secret_trigger(true);
        self.pending_damage_meta = None;
        self.damage_meta_targets.clear();
        let ending_is_play = self
            .play_stack
            .last()
            .is_some_and(|f| f.block_type == "PLAY");
        if ending_is_play {
            if let Some(frame) = self.play_stack.last() {
                frame
                    .play_target
                    .seal(self.tag_int(frame.entity_id, "COUNTER") != 0);
            }
            self.flush_pending_play_zone();
            self.release_suppressed_play_ctrl();
        }
        if let Some(frame) = self.play_stack.pop() {
            if let Some((player_id, _, spent)) = frame.payment {
                let card_type = self.tag_of(frame.entity_id, "CARDTYPE");
                let minion = card_type == Some("MINION");
                let played_card = !self.is_bg() && card_type.is_some_and(|ct| ct != "HERO_POWER");
                if minion {
                    self.emit(PowerEvent::PlayerTag {
                        player_id,
                        tag: crate::events::MINION_MANA_SPENT_TAG.to_owned(),
                        value: spent,
                    });
                }
                if played_card {
                    self.emit(PowerEvent::PlayerTag {
                        player_id,
                        tag: crate::events::PLAY_MANA_SPENT_TAG.to_owned(),
                        value: spent,
                    });
                }
            }
            self.emit_power_block_end(&frame);
        }
        // 所在块先于 `SUB_SPELL_END` 结束（损坏日志）：特效随块丢弃，不留给下一段 `SUB_SPELL_END`
        let depth = self.play_stack.len();
        self.sub_spells.retain(|s| s.depth <= depth);
        if self.play_stack.is_empty() {
            self.recycle_terminal_entities();
        }
    }

    /// 白名单卡牌（[`POWER_BLOCK_END_CARD_IDS`]）的 POWER 块结束：
    /// 带块开始时发起者的控制者、`BLOCK_START` 的 `Target=` 实体与该控制者手牌此刻的站位快照。
    /// 卡号按块结束时的实体表取（块内揭示的身份也算）。战棋不发。
    fn emit_power_block_end(&mut self, frame: &PlayFrame) {
        if frame.block_type != "POWER" || self.is_bg() {
            return;
        }
        let card_id = self.card_id_of(frame.entity_id);
        if !POWER_BLOCK_END_CARD_IDS.contains(&card_id.as_str()) {
            return;
        }
        let hand_positions = self.hand_positions_of(frame.actor_controller);
        self.emit(PowerEvent::PowerBlockEnd {
            entity_id: frame.entity_id,
            card_id,
            controller: frame.actor_controller,
            target_entity_id: frame.target_entity_id.filter(|id| *id > 0),
            hand_positions,
        });
    }

    /// 某控制者手牌各实体当前的 `(实体 id, ZONE_POSITION)`（取解析器实体表，不取 tracker），
    /// 按站位、实体 id 排序；站位缺失或畸形记 0。塔雅类「先打出再算位置」的坑：这里的站位是
    /// 块结束时的，不是打出前的。
    fn hand_positions_of(&self, controller: i64) -> Vec<(i64, i64)> {
        let mut out: Vec<(i64, i64)> = self
            .entities
            .iter()
            .filter(|(_, e)| {
                e.tags.get("ZONE").is_some_and(|z| z == "HAND")
                    && e.tags
                        .get("CONTROLLER")
                        .is_some_and(|c| int_or_zero(c) == controller)
            })
            .map(|(id, e)| {
                let position = e
                    .tags
                    .get("ZONE_POSITION")
                    .and_then(|v| strict_int(v))
                    .unwrap_or(0);
                (*id, position)
            })
            .collect();
        out.sort_unstable_by_key(|&(id, position)| (position, id));
        out
    }

    /// `SUB_SPELL_START` / `Targets[i] = …` / `SUB_SPELL_END`。这些行
    /// 一直只用来关闭当前实体定义块（照旧）；现在另记特效栈，`SUB_SPELL_END` 时按白名单 prefab 发
    /// [`PowerEvent::SubSpellEnd`]。认领了这一行返回 `true`；`Source = …` 行不认领（`SUB_SPELL_START`
    /// 已带 `Source=`），照旧走「其他行」。
    fn handle_sub_spell_line(&mut self, t: &str) -> bool {
        if let Some(m) = RE_SUB_SPELL_START.captures(t) {
            self.close_pending();
            self.open_sub_spell(&m[1], &m[2]);
            return true;
        }
        if t == "SUB_SPELL_END" {
            self.close_pending();
            self.close_sub_spell();
            return true;
        }
        if let Some(m) = RE_SUB_SPELL_TARGET.captures(t) {
            self.close_pending();
            let target = Self::ref_entity_id(&m[1]).filter(|id| *id > 0);
            if let (Some(frame), Some(id)) = (self.sub_spells.last_mut(), target) {
                frame.targets.push(id);
            }
            return true;
        }
        false
    }

    /// 入栈一段特效：prefab 取 `SpellPrefabGUID=` 冒号前；`Source=0` 时用所在块的发起实体
    /// （不在块内则为 0）。只读引用里的 id，不回写实体表。
    fn open_sub_spell(&mut self, prefab_guid: &str, source: &str) {
        let prefab = prefab_guid
            .split_once(':')
            .map_or(prefab_guid, |(prefab, _)| prefab);
        let source_entity_id = Self::ref_entity_id(source)
            .filter(|id| *id > 0)
            .or_else(|| self.play_stack.last().map(|b| b.entity_id))
            .filter(|id| *id > 0)
            .unwrap_or(0);
        if self.sub_spells.len() >= MAX_SUB_SPELL_STACK {
            self.sub_spells.remove(0);
        }
        self.sub_spells.push(SubSpellFrame {
            prefab: prefab.to_owned(),
            source_entity_id,
            depth: self.play_stack.len(),
            targets: Vec::new(),
        });
    }

    /// `SUB_SPELL_END`：出栈；白名单 prefab（[`SUB_SPELL_PREFABS`]）发事件，来源卡号与控制者按此刻
    /// 的实体表取（来源为 0 时卡号空、控制者 0，仍然发出，由消费侧决定）。战棋不发。
    fn close_sub_spell(&mut self) {
        let Some(frame) = self.sub_spells.pop() else {
            return;
        };
        if self.is_bg() || !SUB_SPELL_PREFABS.contains(&frame.prefab.as_str()) {
            return;
        }
        let source = frame.source_entity_id;
        self.emit(PowerEvent::SubSpellEnd {
            prefab: frame.prefab,
            source_entity_id: source,
            source_card_id: self.card_id_of(source),
            controller: self.controller_of(source),
            targets: frame.targets,
        });
    }

    /// `META_DATA` 头行与随后的 `Info[i]` 行（头行给出 InfoCount，用有界计数器接住）：
    /// 构筑 DAMAGE 的实际伤害量（已含护甲吸收）与受击目标；JOUST 双方各亮一张牌库牌（牌库身份的一条来源）。
    /// 认领了这一行返回 `true`。
    fn handle_meta_line(&mut self, t: &str) -> bool {
        if let Some(meta) = RE_META_DATA.captures(t) {
            self.close_pending();
            self.damage_meta_targets.clear();
            let count = js_parse_int(&meta[3]).unwrap_or(0).clamp(0, 16);
            // 伤害量畸形时不当 0，这次伤害不计
            self.pending_damage_meta = (&meta[1] == "DAMAGE" && count > 0 && !self.is_bg())
                .then(|| strict_int(&meta[2]))
                .flatten()
                .map(|amount| (amount, count, count == 1));
            self.pending_joust_infos = if &meta[1] == "JOUST" { count } else { 0 };
            return true;
        }
        if let Some((amount, remaining, single)) = self.pending_damage_meta {
            if let Some(info) = RE_META_INFO.captures(t) {
                self.pending_damage_meta =
                    (remaining > 1).then_some((amount, remaining - 1, single));
                if let Some(id) = self.resolve_ref(&info[1]) {
                    if self.damage_meta_targets.insert(id) {
                        self.emit_damage_taken(id, amount, single);
                    }
                }
                return true;
            }
            self.pending_damage_meta = None;
        }
        if self.pending_joust_infos > 0 {
            if let Some(info) = RE_META_INFO.captures(t) {
                self.pending_joust_infos -= 1;
                self.emit_joust(&info[1]);
                return true;
            }
            self.pending_joust_infos = 0;
        }
        false
    }

    fn emit_joust(&mut self, raw_ref: &str) {
        let entity = self.resolve_ref(raw_ref);
        let card_id = RE_REF_BRACKET_CARD
            .captures(raw_ref)
            .map(|c| c[1].to_owned())
            .filter(|c| !c.is_empty())
            .or_else(|| {
                entity
                    .map(|id| self.card_id_of(id))
                    .filter(|c| !c.is_empty())
            });
        if let (Some(id), Some(card_id)) = (entity, card_id) {
            let ev = PowerEvent::Joust {
                entity_id: id,
                card_id,
                controller: self.tag_int(id, "CONTROLLER"),
                zone: self.tag_str(id, "ZONE"),
            };
            self.emit(ev);
        }
    }

    /* -------------------------------------------------- DebugPrintGame */

    fn handle_game_info(&mut self, t: &str) {
        if let Some(m) = RE_GI_BUILD.captures(t) {
            self.meta.build_number = js_parse_int(&m[1]);
        } else if let Some(m) = RE_GI_GAMETYPE.captures(t) {
            // 构筑双人模式（37.0）的数值写法统一成名字；类型变化时记一行「未支持的模式」
            let gt = match &m[1] {
                "14" => "GT_HEARTHSTONE_DUOS_RANDOMS",
                "15" => "GT_HEARTHSTONE_DUOS_TEAMS",
                other => other,
            }
            .to_owned();
            if hm_contract::game_type::is_constructed_duos(Some(&gt))
                && self.meta.game_type.as_deref() != Some(gt.as_str())
            {
                self.push_diag_note(format!(
                    "未支持的模式：GameType={}（构筑双人模式；本局不记战绩，对手区可能混入队友）",
                    &m[1]
                ));
            }
            self.meta.game_type = Some(gt);
            self.fill_queued_zero_tags();
        } else if let Some(m) = RE_GI_FORMAT.captures(t) {
            self.meta.format_type = Some(m[1].to_owned());
        } else if let Some(m) = RE_GI_SCENARIO.captures(t) {
            self.meta.scenario_id = js_parse_int(&m[1]);
        } else if let Some(m) = RE_GI_PLAYERNAME.captures(t) {
            let pid = js_parse_int(&m[1]).unwrap_or(0);
            let name = m[2].trim().to_owned();
            let named = !name.is_empty() && name != UNKNOWN_PLAYER;
            self.name_lines_seen = self.name_lines_seen.saturating_add(1);
            match self.players.get_mut(&pid) {
                Some(slot) => {
                    if named {
                        slot.name = Some(name.clone());
                    }
                }
                None => {
                    self.players.insert(
                        pid,
                        PlayerSlot {
                            player_id: pid,
                            entity_id: 0,
                            name: if named { Some(name.clone()) } else { None },
                        },
                    );
                }
            }
            if named {
                self.printed_names = self.printed_names.saturating_add(1);
                self.emit(PowerEvent::PlayerName {
                    player_id: pid,
                    name,
                });
            }
            self.try_resolve_local_from_names();
            if self.local_via_names {
                self.flush_deferred_local();
            }
            return;
        }
        // 每局 6–10 行 DebugPrintGame，下游按快照幂等：只在 meta 真变化时发
        let key = format!(
            "{}|{}|{}|{}",
            self.meta
                .build_number
                .map(|v| v.to_string())
                .unwrap_or_default(),
            self.meta.game_type.clone().unwrap_or_default(),
            self.meta.format_type.clone().unwrap_or_default(),
            self.meta
                .scenario_id
                .map(|v| v.to_string())
                .unwrap_or_default(),
        );
        if key == self.last_meta_key {
            return;
        }
        self.last_meta_key = key;
        self.emit(PowerEvent::GameMeta {
            build_number: self.meta.build_number,
            game_type: self.meta.game_type.clone(),
            format_type: self.meta.format_type.clone(),
            scenario_id: self.meta.scenario_id,
        });
    }

    /// 天梯局对手初始为 `UNKNOWN HUMAN PLAYER`，唯一有名者即本地；好友局 / 观战双方真名同批打印，
    /// 先被命名者只是暂定，由 `note_setup_reveal` 用调度期揭示交叉校验（冲突 → 不记战绩）。
    fn try_resolve_local_from_names(&mut self) {
        if self.players.len() < 2 {
            return;
        }
        let named: Vec<i64> = self
            .players
            .values()
            .filter(|p| p.name.is_some())
            .map(|p| p.player_id)
            .collect();
        if named.len() >= 2 {
            // 好友局真实行序：调度期揭示先锁定本地（弱启发），双方真名随后才到。揭示只发生在
            // 本地玩家身上，本地槽也被命名 → 与名字解析同等可信。名字先到的旧行序
            // 走下面单名分支、由 note_setup_reveal 交叉校验，不受影响
            let local_named = self
                .players
                .get(&self.local_player_id)
                .is_some_and(|p| p.name.is_some());
            if self.local_player_id != 0
                && !self.local_via_names
                && self.local_conflict_pid == 0
                && local_named
                && !self.is_bg()
            {
                self.local_via_names = true;
            }
            return;
        }
        if named.len() != 1 {
            return;
        }
        let named_pid = named[0];
        if self.local_player_id == 0 {
            self.set_local_player(named_pid, true);
            return;
        }
        // CREATE_GAME 常先揭示起手、后打印 BattleTag：弱启发已锁同一 pid 时升级为名字解析。
        if !self.local_via_names && named_pid == self.local_player_id {
            self.local_via_names = true;
            return;
        }
        // 天梯 / 休闲 / 竞技场只打印本地一人的 BattleTag，唯一真名者就是本地：压过弱启发
        // （真机缺陷 #7 / #8：弱启发锁错一方后名字永远纠正不回来，我方起手被当成对手手牌、
        // 终局又因「仅弱启发」不记战绩）。战棋的名字口径不同、观战时被揭示的是被观战者，都不改认
        // 名字行未到齐时「只有一个真名」还不算唯一（好友局第二个真名可能在下一行）
        let all_name_lines = self.name_lines_seen >= self.players.len();
        if !self.local_via_names && all_name_lines && !self.is_bg() && !self.spectating {
            self.correct_local_to_named(named_pid);
        }
    }

    /// 弱启发锁定的本地与唯一真名玩家不一致：改认后者（`local_via_names = true`）并记一条诊断。
    /// `localPlayer` 若还压着（开局阶段内，见 `local_emit_deferred`）由随后的
    /// [`PowerLogParser::flush_deferred_local`] 发更正后的；已发过则立即补发一次更正。
    fn correct_local_to_named(&mut self, named_pid: i64) {
        let weak_pid = self.local_player_id;
        self.local_player_id = named_pid;
        self.local_via_names = true;
        let src = self.weak_local_src.as_ref().map_or_else(
            || "未记录".to_owned(),
            |s| {
                format!(
                    "实体 {} {} 区 {} 阶段 {}",
                    s.entity_id,
                    if s.card_id.is_empty() {
                        "?"
                    } else {
                        &s.card_id
                    },
                    s.zone,
                    s.phase
                )
            },
        );
        let note = format!(
            "弱启发锁定的本地玩家 {weak_pid} 与唯一真名玩家 {named_pid} 不一致，改认后者；锁定来源：{src}{}",
            if self.local_emit_deferred {
                ""
            } else {
                "（localPlayer 已先发出，此前事件已按旧本地归属）"
            }
        );
        if self.diag_notes.len() >= UNRECORDED_NOTES_MAX {
            self.diag_notes.remove(0);
        }
        self.diag_notes.push(note);
        if !self.local_emit_deferred {
            let name = self.players.get(&named_pid).and_then(|p| p.name.clone());
            self.emit(PowerEvent::LocalPlayer {
                player_id: named_pid,
                name,
            });
        }
    }

    /// 发出压着的 `localPlayer`（见 `local_emit_deferred`）。不在压着时是空操作。
    fn flush_deferred_local(&mut self) {
        if !self.local_emit_deferred {
            return;
        }
        self.local_emit_deferred = false;
        let player_id = self.local_player_id;
        if player_id == 0 {
            return;
        }
        let name = self.players.get(&player_id).and_then(|p| p.name.clone());
        self.emit(PowerEvent::LocalPlayer { player_id, name });
    }

    /// 开局 / 调度阶段手牌 / 牌库揭示只发生在本地玩家身上。
    fn note_setup_reveal(&mut self, entity_id: i64, controller: i64, zone: &str) {
        if controller == 0 || (zone != "HAND" && zone != "DECK") {
            return;
        }
        // 只用开局 / 调度阶段。MAIN 里对手打出牌也会 SHOW_ENTITY 且 zone 仍是 HAND，
        // 不能凭 lastTurn≤1 把对方出牌当成「本地手牌揭示」而标冲突。
        if !self.setup_phase && !self.mulligan_phase {
            return;
        }
        if self.local_player_id == 0 {
            self.weak_local_src = Some(WeakLocalSrc {
                entity_id,
                card_id: self.card_id_of(entity_id),
                zone: zone.to_owned(),
                phase: if self.setup_phase {
                    "setup"
                } else {
                    "mulligan"
                },
            });
            // 开局阶段内、DebugPrintGame 还没打印（2026 行序）：先只在解析器内锁定，`localPlayer`
            // 等名字确认 / 更正后再发（真机缺陷 #7，见 `local_emit_deferred`）
            if self.setup_phase && self.meta.game_type.is_none() {
                self.local_player_id = controller;
                self.local_via_names = false;
                self.local_emit_deferred = true;
            } else {
                self.set_local_player(controller, false);
            }
            return;
        }
        // 只有 DebugPrintGame 同批打印了双方真名（好友局 / 观战）时「先被命名者」才是暂定的；
        // 对手名字是调度期认领来的（天梯 / 休闲 / 竞技场）不算双名：本地已由唯一打印的 BattleTag
        // 确认，调度期对手的牌被揭示（开局效果等）不是反证
        if controller != self.local_player_id
            && self.local_via_names
            && self.local_conflict_pid == 0
            && self.printed_names >= 2
            && !self.is_bg()
        {
            self.local_conflict_pid = controller;
        }
    }

    fn set_local_player(&mut self, player_id: i64, via_names: bool) {
        if self.local_player_id != 0 {
            return;
        }
        self.local_player_id = player_id;
        self.local_via_names = via_names;
        let name = self.players.get(&player_id).and_then(|p| p.name.clone());
        self.emit(PowerEvent::LocalPlayer { player_id, name });
    }

    /// PLAYSTATE 的实体引用可能是玩家名、数字实体 id 或 `[]` 引用，统一解析到 playerId。
    fn handle_play_state(&mut self, reference: &str, value: &str) {
        let r = reference.trim();
        let mut pid = 0;
        if RE_ALL_DIGITS.is_match(r) {
            pid = self.player_id_of_entity(js_parse_int(r).unwrap_or(0));
        } else if r.starts_with('[') {
            pid = match self.resolve_ref(r) {
                Some(id) => self.player_id_of_entity(id),
                None => 0,
            };
        } else {
            // 不提前退出：同名多槽时取**最后**一个匹配
            for p in self.players.values() {
                if p.name.as_deref() == Some(r) {
                    pid = p.player_id;
                }
            }
            if pid == 0 {
                if let Some((claimed_pid, _)) = self.claim_unnamed_opponent(r) {
                    pid = claimed_pid;
                }
            }
        }
        if pid == 0 {
            return;
        }
        if value == "CONCEDED" {
            // 开局已写 PLAYING，投降只能覆盖非终局态；日志止于 CONCEDED（无后续 LOST）时结果仍可判
            let prev = self.results_by_pid.get(&pid).map(String::as_str);
            if prev.is_none() || prev == Some("PLAYING") || prev == Some("INVALID") {
                self.results_by_pid.insert(pid, "CONCEDED".to_owned());
            }
            return;
        }
        self.results_by_pid.insert(pid, value.to_owned());
    }

    /// 玩家实体的 TEAM_ID（战棋 Duo；无该 tag 返回 `None`）。
    fn team_id_of(&self, player_id: i64) -> Option<i64> {
        let slot = self.players.get(&player_id)?;
        let raw = self.tag_of(slot.entity_id, "TEAM_ID")?;
        js_parse_int(raw)
    }

    /// 是否 GameEntity / 玩家实体（其初始 ZONE 赋值不算区移动）。
    fn is_meta_entity(&self, id: i64) -> bool {
        if id == self.game_entity_id {
            return true;
        }
        if let Some(ct) = self.tag_of(id, "CARDTYPE") {
            if ct == "GAME" || ct == "PLAYER" {
                return true;
            }
        }
        self.player_id_of_entity(id) > 0
    }
}

/* ------------------------------------------------------------ 标签应用 */

impl PowerLogParser {
    fn apply_tag(
        &mut self,
        id: i64,
        tag: &str,
        value: &str,
        silent_zone: bool,
        log_time: Option<&str>,
    ) {
        let raw_tag = tag;
        let tag = stored_tag_name(tag, self.is_bg());
        if let Some(definition) = self
            .pending_entity
            .as_mut()
            .filter(|d| d.id == id && d.zero_fill)
        {
            definition.zero_fill_seen |= zero_fill_bit(tag);
        }
        let (old, count_changed) = self.set_tag_tracked(id, tag, value);
        self.note_origin_tag(id, tag, value);
        if self.is_bg() && CONSTRUCTED_KEYWORD_TAGS.contains(&tag) {
            return;
        }

        // 定义块内先缓存最终值，避免 GameTag 数值序导致身份未知时漏发；
        // 同时不在块内即时发出，防止收尾重放产生重复副作用。
        if DEFERRED_COMBAT_TAGS.contains(tag) {
            if let Some(definition) = self.pending_entity.as_mut().filter(|d| d.id == id) {
                definition.combat_tags.insert(tag.to_owned());
                return;
            }
        }

        // 奥秘职业 / 锁定、反制、预备、兆示等标签（名字与数值两种写法都认，统一成名字转发）
        if self.forward_secret_and_counter_tag(id, tag, value) {
            return;
        }

        // 泰坦 / 古神技能、克苏恩技能、拼装等 37.0 标签（名字与数值写法都认，统一成名字转发）
        if let Some((name, forward)) = be_tag_name(tag) {
            self.note_be_tag_form(id, raw_tag, name);
            if forward {
                self.forward_be_tag(id, name, value);
                return;
            }
        }

        // `BACON_SUBSET_*` 在真实日志（2019 / 2022 / 2024）里都挂在随从上，标记随从属于哪个子集，
        // GameEntity 上从来没有；本局可用种族只能读内存（HDT 同口径），日志侧不再转发。

        match tag {
            "CARD_TARGET" => self.note_play_target(id, value),
            _ if CONTROLLER_COUNTER_TAGS.contains(&tag) => {
                self.note_controller_counter(id, tag, value);
            }
            "NUM_RESOURCES_SPENT_THIS_GAME" => {
                if !silent_zone && !self.is_entity_definition(id) {
                    self.note_play_payment(id, int_or_zero(value), old.as_deref());
                }
            }
            "CARDTYPE" => {
                if count_changed {
                    if let Some(definition) = self.pending_entity.as_mut().filter(|d| d.id == id) {
                        definition.count_dirty = true;
                    } else {
                        self.emit_counts();
                    }
                }
            }
            "ZONE" => self.apply_zone_tag(id, value, silent_zone, old.as_deref()),
            "CREATOR" | "CREATOR_DBID" => {
                // 创建者标签在实体入区之后才补到（如对手手牌的衍生牌）：
                // 定义块内的由 zone/reveal 事件自带，这里只处理块外的独立 TAG_CHANGE
                if !silent_zone && !self.is_entity_definition(id) && old.as_deref() != Some(value) {
                    self.emit_creator_update(id, tag, value);
                }
            }
            "CONTROLLER" => {
                // 控制权变更（精神控制 / 偷手牌 / 换库等）。创建块（silentZone）与初始赋值不算
                if let Some(old) = old.filter(|old| !silent_zone && old != value) {
                    self.apply_controller_change(id, int_or_zero(&old), int_or_zero(value));
                }
            }
            "TURN" => {
                if id == self.game_entity_id {
                    self.last_turn = js_parse_int(value)
                        .filter(|v| *v != 0)
                        .unwrap_or(self.last_turn);
                    self.emit_turn();
                }
            }
            "CURRENT_PLAYER" => {
                let pid = self.player_id_of_entity(id);
                if pid != 0 && value == "1" {
                    self.current_player_id = pid;
                    self.emit_turn();
                }
            }
            "PROPOSED_DEFENDER" => {
                // 攻击目标被改写（误导 / 崇高牺牲等重定向）：伤害归因必须跟随真实防御者。
                // 该标签挂在 GameEntity 上；更新最近一层 ATTACK 块的目标
                let tid = js_parse_int(value).unwrap_or(0);
                if id == self.game_entity_id && tid > 0 {
                    if let Some(frame) = self
                        .play_stack
                        .iter_mut()
                        .rev()
                        .find(|b| b.block_type == "ATTACK")
                    {
                        frame.target_entity_id = Some(tid);
                    }
                }
            }
            "STEP" => self.apply_step_tag(id, value),
            "STATE" => {
                if value == "COMPLETE" && id == self.game_entity_id {
                    self.emit_game_over(log_time);
                }
            }
            "HERO_ENTITY" => self.apply_hero_entity_tag(id, value),
            "PLAYER_ID" => self.apply_player_id_tag(id, tag, value),
            "TEAM_ID" => {
                // 战棋 Duo：玩家实体携带 TEAM_ID（同队同值）。仅对玩家实体发出，
                // 供 tracker 识别队友（队友随从 / 计数不得混入「对手」侧）
                let pid = self.player_id_of_entity(id);
                if pid != 0 {
                    self.emit(PowerEvent::PlayerTeam {
                        player_id: pid,
                        team_id: int_or_zero(value),
                    });
                }
            }
            "FATIGUE" => {
                let pid = self.player_id_of_entity(id);
                if pid != 0 {
                    self.emit(PowerEvent::Fatigue {
                        player_id: pid,
                        value: int_or_zero(value),
                    });
                }
            }
            // 玩家实体计数器标签；青玉魔像随从若带 JADE_GOLEM，用 CONTROLLER 会盖掉玩家计数，
            // 因此这一组只认玩家实体。
            "CORPSES"
            | "CORPSES_SPENT_THIS_GAME"
            | "CURRENT_EXCAVATE_TIER"
            | "MAXRESOURCES"
            | "OVERLOAD_OWED"
            | "OVERLOAD_LOCKED"
            | "OVERLOAD_THIS_GAME"
            | "NUM_TIMES_HERO_POWER_USED_THIS_GAME"
            | "RESOURCES"
            | "RESOURCES_USED"
            // 硬币 / 激活后的临时水晶，不转发会导致剩余法力少报
            | "TEMP_RESOURCES"
            // 战棋下回合金币 / 血宝石的真实标签名（HearthDb）
            | "BACON_PLAYER_EXTRA_GOLD_NEXT_TURN"
            | "BACON_PLAYER_OVERDRAWN_GOLD_NEXT_TURN"
            | "BACON_BLOODGEMBUFFATKVALUE"
            | "BACON_BLOODGEMBUFFHEALTHVALUE"
            | "BACON_OLD_GOD_ATTACK"
            | "BACON_OLD_GOD_HEALTH"
            | "JADE_GOLEM"
            | "PLAYED_CTHUN_EYE"
            | "PLAYED_CTHUN_BODY"
            | "PLAYED_CTHUN_MAW"
            | "PLAYED_CTHUN_HEART"
            // `card-support-questions.md` Q17：晶角雄鹿的治疗量，日志只挂在玩家实体上
            | "AMOUNT_HEALED_THIS_GAME" => {
                let pid = self.player_id_of_entity(id);
                if pid != 0 {
                    let observed_state = !self.is_bg()
                        && matches!(
                            tag,
                            "CORPSES" | "RESOURCES" | "RESOURCES_USED" | "TEMP_RESOURCES"
                        );
                    self.emit(PowerEvent::PlayerTag {
                        player_id: pid,
                        tag: tag.to_owned(),
                        value: if observed_state {
                            strict_int(value).unwrap_or(-1)
                        } else {
                            int_or_zero(value)
                        },
                    });
                }
            }
            // 祈求 / 灌注 / 星舰可能挂在英雄上；克苏恩加成常挂在 SETASIDE 代理随从上。
            "INVOKE_COUNTER"
            | "CTHUN_ATTACK_BUFF"
            | "CTHUN_HEALTH_BUFF"
            | "IMBUES_THIS_GAME"
            | "STARSHIP_LAUNCH_COST_DISCOUNT" => {
                let mut pid = self.player_id_of_entity(id);
                if pid == 0 {
                    pid = self.tag_int(id, "CONTROLLER");
                }
                if pid != 0 {
                    self.emit(PowerEvent::PlayerTag {
                        player_id: pid,
                        tag: tag.to_owned(),
                        value: int_or_zero(value),
                    });
                }
            }
            "ASTEROID_EXTRA_DAMAGE" => self.forward_asteroid_extra_damage(id, value),
            "HIDDEN_SCRIPT_DATA_4" | "HIDDEN_SCRIPT_DATA_5" | "HIDDEN_SCRIPT_DATA_6" => {
                self.forward_hidden_script_data(id, tag, value);
            }
            // `USE_ALTERNATE_CARD_TEXT`（955）：锐目侦察兵 `EDR_950` 与 `TAG_SCRIPT_DATA_NUM_6`
            // 配对，0 = 不再知道下一张；别的实体也带它（替换文本），解析器不按区过滤，tracker 按卡号认。
            // `DISPLAY_CARD_ON_MOUSEOVER`（1078，关联牌 dbfId：阿扎达斯之锤 / 恐怖之卵 /
            // 上层精灵学徒的衍生牌）、`TAG_SCRIPT_DATA_ENT_1`（4，要重放那张牌的实体 id：乌索尔的光环）、
            // `SHATTERED`（4240，时间之沙碎裂过的创建牌）；取值规则见 `constructed_entity_tag_value`
            "HAS_BEEN_REBORN"
            | "IS_NIGHTMARE_BONUS"
            | "TAG_SCRIPT_DATA_NUM_6"
            | "LAUNCHPAD"
            | "PARENT_CARD"
            | "USE_ALTERNATE_CARD_TEXT"
            | "DISPLAY_CARD_ON_MOUSEOVER"
            | "TAG_SCRIPT_DATA_ENT_1"
            | "SHATTERED" => self.note_constructed_entity_tag(id, tag, value),
            // 合计法伤只认玩家实体：手里的法术牌也带这个标签，那是单张牌的数值。
            // SPELLPOWER_DOUBLE 生效时这里仍是未翻倍的合计。
            "CURRENT_SPELLPOWER_BASE" => {
                let pid = self.player_id_of_entity(id);
                if pid != 0 {
                    self.emit(PowerEvent::PlayerTag {
                        player_id: pid,
                        tag: "CURRENT_SPELLPOWER".to_owned(),
                        value: int_or_zero(value),
                    });
                }
            }
            // 法伤翻倍的层数只认玩家实体：带翻倍光环的牌自身定义里也可能有这个标签。
            // 层数读不出来就不发，tracker 那边保持未知。
            "SPELLPOWER_DOUBLE" => {
                let pid = self.player_id_of_entity(id);
                if let Some(layers) = strict_int(value).filter(|n| pid != 0 && *n >= 0) {
                    self.emit(PowerEvent::PlayerTag {
                        player_id: pid,
                        tag: tag.to_owned(),
                        value: layers,
                    });
                }
            }
            // COPIED_FROM_ENTITY_ID / LINKED_ENTITY 是复制来源：牌库里的复制牌据此反查原牌身份。
            // TAG_SCRIPT_DATA_NUM_1 / 2 是附魔的一对数值（血宝石：攻记 NUM_1、血记 NUM_2）。
            "ZONE_POSITION"
            | "COPIED_FROM_ENTITY_ID"
            | "LINKED_ENTITY"
            | "DURABILITY"
            | "LOCATION_ACTION_COOLDOWN"
            | "FORGED"
            | "NUM_TURNS_IN_HAND"
            | "ATTACHED"
            | "TAG_SCRIPT_DATA_NUM_1"
            | "TAG_SCRIPT_DATA_NUM_2" => self.emit_entity_tag(id, tag, value),
            "COST" => {
                if self.is_entity_definition(id) {
                    return;
                }
                if self.tag_of(id, "ZONE") == Some("HAND")
                    || (!self.is_bg() && matches!(self.tag_of(id, "ZONE"), Some("PLAY" | "DECK")))
                {
                    self.emit_entity_tag(id, tag, value);
                }
            }
            "PREMIUM" => {
                // 战棋三连提示必须按实体品质排除金色随从，不能依赖并不通用的 `_G` cardId 约定。
                // 注意：这一支**不带** cardType / zone（金标口径的事件形状）。
                let ev = PowerEvent::EntityTag {
                    pending_two_mana_cancelled: false,
                    entity_id: id,
                    controller: self.tag_int(id, "CONTROLLER"),
                    card_id: self.card_id_of(id),
                    tag: tag.to_owned(),
                    value: int_or_zero(value),
                    card_type: None,
                    zone: None,
                };
                self.emit(ev);
            }
            "QUEST_PROGRESS"
            | "QUEST_PROGRESS_TOTAL"
            | "PLAYER_LEADERBOARD_PLACE"
            | "PLAYER_TECH_LEVEL"
            // 战棋身份 / Duo：出战者、队友、队伍、酒馆座位标记
            | "BACON_CURRENT_COMBAT_PLAYER_ID"
            | "BACON_DUO_TEAMMATE_PLAYER_ID"
            | "NEXT_OPPONENT_TEAMMATE_PLAYER_ID"
            | "BACON_DUO_TEAM_ID"
            | "BACON_DUMMY_PLAYER" => self.emit_entity_tag(id, tag, value),
            "NEXT_OPPONENT_PLAYER_ID" => {
                // 战棋：按玩家记交手对手（玩家实体，或该玩家控制的英雄），用时取本地玩家那条
                let mut pid = self.player_id_of_entity(id);
                if pid == 0 && self.tag_of(id, "CARDTYPE") == Some("HERO") {
                    pid = self.tag_int(id, "CONTROLLER");
                }
                if pid != 0 {
                    self.bg_next_opp_by_pid.insert(pid, int_or_zero(value));
                }
                self.emit_entity_tag(id, tag, value);
            }
            "USED_REWIND" => {
                // 回溯已使用（GameTag 3945）：独立 TAG_CHANGE 值变大即一次回溯边界
                // （定义块 / 重连快照里的初值不是边界）
                if !self.is_entity_definition(id)
                    && int_or_zero(value) > old.as_deref().map_or(0, int_or_zero)
                {
                    self.live_definitions = false;
                    self.emit(PowerEvent::Rewind {
                        source: "USED_REWIND".to_owned(),
                    });
                }
            }
            "EXHAUSTED" => {
                // 战棋英雄技能「本回合已用」信号（D5）：仅 HERO_POWER 实体需要转发。
                if self.tag_of(id, "CARDTYPE") == Some("HERO_POWER") {
                    self.emit_entity_tag(id, tag, value);
                }
            }
            // 生命 DAMAGE 的增量不是「受到伤害」：护甲换血、设定生命值（阿莱克丝塔萨）也会推高它。
            // 受到伤害只认 `Meta=DAMAGE`（handle_meta_line）。
            "DAMAGE" => self.emit_combat_tag(id, tag, value),
            "HEALTH" | "ARMOR" | "ATK" | "TAUNT" | "DIVINE_SHIELD" | "POISONOUS" | "VENOMOUS"
            | "WINDFURY" | "MEGA_WINDFURY" | "CLEAVE" | "REBORN" | "DEATHRATTLE" | "STEALTH"
            | "FROZEN" | "DORMANT" | "LIFESTEAL" | "SILENCED" | "IMMUNE" | "CANT_ATTACK"
            | "RUSH" | "CHARGE" | "ELUSIVE" | "IMMUNE_WHILE_ATTACKING" => {
                self.emit_combat_tag(id, tag, value);
            }
            _ => {
                if !self.is_bg() && !self.is_entity_definition(id)
                    && matches!(self.tag_of(id, "ZONE"), Some("HAND" | "PLAY"))
                    && crate::markers::is_entity_keyword(tag)
                {
                    self.emit_entity_tag(id, tag, value);
                }
            }
        }
    }

    /// 块外独立到达的 CREATOR / CREATOR_DBID（实体入区之后才补到）。
    fn emit_creator_update(&mut self, id: i64, tag: &str, value: &str) {
        let creator_card_id = if tag == "CREATOR" {
            self.creator_card_id_of(id)
        } else {
            None
        };
        let creator_dbf_id = if tag == "CREATOR_DBID" {
            int_or_none(value)
        } else {
            None
        };
        if creator_card_id.is_some() || creator_dbf_id.is_some() {
            let ev = PowerEvent::CreatorUpdate {
                entity_id: id,
                controller: self.tag_int(id, "CONTROLLER"),
                zone: self.tag_str(id, "ZONE"),
                creator_card_id,
                creator_dbf_id,
            };
            self.emit(ev);
        }
    }

    /// `applyTag` 的 `case 'CONTROLLER'`：已有控制者之后的换控。
    fn apply_controller_change(&mut self, id: i64, from_c: i64, to_c: i64) {
        if from_c == 0 || to_c == 0 || from_c == to_c {
            return;
        }
        let suppress_hand_control = self
            .pending_entity
            .as_ref()
            .is_some_and(|d| d.id == id && d.zone.is_none() && d.ctrl.is_none())
            && self.tag_of(id, "ZONE") == Some("HAND")
            && self.play_actor_controller(id) == Some(from_c);
        let suppressed = PendingCtrl {
            from: from_c,
            to: to_c,
        };
        if let Some(definition) = self.pending_entity.as_mut().filter(|d| d.id == id) {
            if suppress_hand_control {
                // 发起方 PLAY 块里的揭示定义块（对手打出的牌先 SHOW_ENTITY 再移区）同样可能带
                // 手牌换控：对手的伪装随从打到我方一侧。与块外「CONTROLLER 先于 ZONE」同口径压住，
                // 随后的 ZONE=PLAY 带着发起方发出；块尾仍在手里才补发换控。
                // 定义块内 ZONE 已先变时换控照旧并进那条 zone 事件
                self.suppressed_play_ctrl.insert(id, suppressed);
                definition.count_dirty = true;
            } else {
                match definition.ctrl.as_mut() {
                    Some(c) => c.to = to_c,
                    None => definition.ctrl = Some(suppressed),
                }
            }
        } else if self.pending_play_zones.iter().any(|p| p.entity_id == id) {
            // 打出的区移动已挂起（ZONE 先于 CONTROLLER）：换控并进那条 zone 事件
            // （controller = 新控制者、from_controller = 发起方），不另发「换控」
            self.emit_counts();
        } else if self.tag_of(id, "ZONE") == Some("HAND")
            && self.play_actor_controller(id) == Some(from_c)
        {
            // 发起方自己的 PLAY 块里手牌换控（伪装随从打到另一侧，CONTROLLER 先于 ZONE）：
            // 这是打出的一部分，不是「偷牌」。先压住，随后的 ZONE=PLAY 带着发起方发出；
            // 块结束时仍在手里（没有移区）才补发这条换控
            self.suppressed_play_ctrl.insert(id, suppressed);
            self.emit_counts();
        } else {
            let ev = PowerEvent::ControlChange {
                entity_id: id,
                card_id: self.card_id_of(id),
                from_controller: from_c,
                to_controller: to_c,
                zone: self.tag_str(id, "ZONE"),
            };
            self.emit(ev);
            self.emit_counts();
        }
    }

    /// 玩家实体的 `HERO_ENTITY`：当前英雄换成新实体（旧英雄仍留在 `hero_wanted` 以免被回收）。
    fn apply_hero_entity_tag(&mut self, id: i64, value: &str) {
        let pid = self.player_id_of_entity(id);
        if pid == 0 {
            return;
        }
        let hero_eid = js_parse_int(value).unwrap_or(0);
        if hero_eid != 0 {
            self.hero_wanted.insert(hero_eid, pid);
            self.current_hero_by_pid.insert(pid, hero_eid);
        } else {
            self.current_hero_by_pid.shift_remove(&pid);
        }
        let card = self.card_id_of(hero_eid);
        if !card.is_empty() {
            self.emit_hero(pid, hero_eid, &card);
        }
    }

    /// 只有 Player 实体上的 `PLAYER_ID` 定义玩家槽。战棋英雄实体也带它（大厅身份），
    /// 以前一律改写玩家槽：本地玩家的槽被指到英雄实体，7 名对手各生出一个假玩家槽。
    /// 非 Player 实体的改发 entityTag，由战棋包按大厅身份建档。
    fn apply_player_id_tag(&mut self, id: i64, tag: &str, value: &str) {
        let is_player_entity =
            self.tag_of(id, "CARDTYPE") == Some("PLAYER") || self.player_id_of_entity(id) != 0;
        if !is_player_entity {
            self.emit_entity_tag(id, tag, value);
            return;
        }
        let pid = js_parse_int(value).unwrap_or(0);
        if pid == 0 {
            return;
        }
        match self.players.get_mut(&pid) {
            Some(slot) => slot.entity_id = id,
            None => {
                self.players.insert(
                    pid,
                    PlayerSlot {
                        player_id: pid,
                        entity_id: id,
                        name: None,
                    },
                );
            }
        }
    }

    /// `applyTag` 的 `case 'STEP'`：开局 / 调度阶段边界与额外回合。
    fn apply_step_tag(&mut self, id: i64, value: &str) {
        if value == "BEGIN_MULLIGAN" {
            self.setup_phase = false;
            // 开局阶段结束仍没等到能确认本地的名字：按弱启发发出（先于调度事件）
            self.flush_deferred_local();
        }
        if id == self.game_entity_id {
            if value == "BEGIN_MULLIGAN" && !self.mulligan_phase {
                self.mulligan_phase = true;
                self.emit(PowerEvent::Mulligan { active: true });
            } else if self.mulligan_phase && value != "BEGIN_MULLIGAN" {
                self.mulligan_phase = false;
                self.emit(PowerEvent::Mulligan { active: false });
            }
        }
        if self.setup_phase && (value == "MAIN_READY" || value == "MAIN_ACTION") {
            self.setup_phase = false;
            self.flush_deferred_local();
        }
        // 额外回合：TURN 递增后 CURRENT_PLAYER 不变。MAIN_START_TRIGGERS 在正常切回合时
        // 晚于 CURRENT_PLAYER 切换；tracker 对无翻边的 turn 事件不切思考墙钟，
        // 因此这里每回合多发一次是安全的。
        if id == self.game_entity_id && value == "MAIN_START_TRIGGERS" {
            self.emit_turn();
        }
    }

    /// `applyTag` 的 `case 'ZONE'` 分支（单独抽出，正文过长）。
    fn apply_zone_tag(&mut self, id: i64, value: &str, silent_zone: bool, old: Option<&str>) {
        if silent_zone || old == Some(value) {
            return;
        }
        // 首次 ZONE 赋值（实体未经 FULL_ENTITY 定义就直接 TAG_CHANGE/SHOW 到某区）
        // 也要发事件，否则漏记抽牌 / 手牌 / 奥秘：视为 CREATED→value。
        // GameEntity / 玩家实体的初始 ZONE 除外（属于开局定义，不是移动）。
        if old.is_none() && self.is_meta_entity(id) {
            return;
        }
        let from_zone = old.unwrap_or("CREATED").to_owned();
        // 实体定义 / 更新块（SHOW_ENTITY 等）内部：ZONE 行可能先于 CREATOR_DBID/PREMIUM
        // 等标签出现，推迟到块结束（close_pending）再发出，保证事件携带完整标签
        let controller = self.tag_int(id, "CONTROLLER");
        if let Some(definition) = self.pending_entity.as_mut().filter(|d| d.id == id) {
            match definition.zone.as_mut() {
                Some(pz) => pz.to = value.to_owned(),
                None => {
                    // 移动前控制者：若本块已有控制权变化取其旧值（含 PLAY 块里被压住的手牌换控），否则取当前值
                    let suppressed = self.suppressed_play_ctrl.shift_remove(&id);
                    let from_ctrl = match (definition.ctrl, suppressed) {
                        (Some(c), _) | (None, Some(c)) => c.from,
                        (None, None) => controller,
                    };
                    definition.zone = Some(PendingZone {
                        from: from_zone,
                        to: value.to_owned(),
                        from_controller: from_ctrl,
                    });
                }
            }
            return;
        }
        self.flush_pending_play_zone_for(id);
        if self.defer_play_zone(id, &from_zone, value, false) {
            return;
        }
        // PLAY 块里被压住的手牌换控：这次移区不是挂起的那条打出，换控随它一起发出
        let from_ctrl = self.suppressed_play_ctrl.shift_remove(&id).map(|c| c.from);
        self.emit_zone_change(id, &from_zone, value, from_ctrl, false, false);
        if value == "PLAY" {
            self.emit_cached_constructed_play_combat(id, &[]);
        }
        if value == "HAND" {
            self.emit_cached_hand_state(id);
        }
        if value == "DECK" && !self.is_bg() {
            self.emit_cached_cost(id);
        }
    }

    /// 定义块与独立 ZONE 变更共用结算边界，后到的反制标签先于打出消费。
    /// `reveal`：定义块同时揭示了身份，Reveal 随这次 Zone 一起推迟。
    fn defer_play_zone(&mut self, id: i64, from: &str, to: &str, reveal: bool) -> bool {
        let play_seq = self
            .play_stack
            .iter()
            .rfind(|b| b.block_type == "PLAY" && b.entity_id == id)
            .map(|b| b.seq);
        if let Some(block_seq) = play_seq.filter(|_| to == "PLAY" && from != "PLAY") {
            // 深度上限与 play_stack 同源：损坏日志漏 BLOCK_END 时先发出最老的挂起，不静默丢弃
            if self.pending_play_zones.len() >= MAX_PLAY_STACK {
                let oldest = self.pending_play_zones.remove(0);
                self.emit_pending_play_zone(Some(oldest));
            }
            // 移动前控制者取 PLAY 块发起方（块开始时的控制者）：伪装随从「可打到任意一侧」，
            // 块内 CONTROLLER 可能先于 ZONE 改成另一方，此时标签值已是新控制者
            let fc = self
                .play_actor_controller(id)
                .unwrap_or_else(|| self.tag_int(id, "CONTROLLER"));
            self.suppressed_play_ctrl.shift_remove(&id);
            let observed = self.zone_observation(id);
            self.pending_play_zones.push(PendingPlayZone {
                entity_id: id,
                block_seq,
                from: from.to_owned(),
                to: to.to_owned(),
                from_controller: if fc != 0 { Some(fc) } else { None },
                // Live PLAY costs can change before this deferred play is consumed.
                // Preserve the observed entry cost separately for spell accounting.
                cost: (!self.is_bg())
                    .then(|| self.tag_of(id, "COST").and_then(strict_int))
                    .flatten()
                    .filter(|n| *n >= 0),
                secret_triggered_in_play: false,
                reveal,
                observed,
            });
            return true;
        }
        false
    }
}

/* ------------------------------------------------------------ 事件发出 */

impl PowerLogParser {
    fn emit_entity_tag(&mut self, id: i64, tag: &str, value: &str) {
        let ev = PowerEvent::EntityTag {
            pending_two_mana_cancelled: false,
            entity_id: id,
            controller: self.tag_int(id, "CONTROLLER"),
            card_id: self.card_id_of(id),
            tag: tag.to_owned(),
            value: self.entity_tag_value(tag, value),
            card_type: self.tag_opt(id, "CARDTYPE"),
            // 牌库知识模型要按区分流：库内位置与手牌站位语义完全不同
            zone: self.tag_opt(id, "ZONE"),
        };
        self.emit(ev);
    }

    /// 构筑里这几项的观测值参与费用 / 血甲 / 站位 / 计数判断：畸形值记 -1 作废观测，不能当 0。
    /// 战棋保持 `parseInt || 0`。
    fn entity_tag_value(&self, tag: &str, value: &str) -> i64 {
        if !self.is_bg()
            && matches!(
                tag,
                "COST" | "ARMOR" | "ATK" | "ZONE_POSITION" | "TAG_SCRIPT_DATA_NUM_1"
            )
        {
            strict_int(value).unwrap_or(-1)
        } else {
            int_or_zero(value)
        }
    }

    /// 构筑当前英雄：有 `HERO_ENTITY` 时只认该实体；尚未绑定时只认 PLAY 区，
    /// 避免手牌 / 牌库 / SETASIDE 英雄牌的印刷 HEALTH/ARMOR 盖掉场上英雄。
    fn is_constructed_current_hero(&self, id: i64) -> bool {
        let pid = self.tag_int(id, "CONTROLLER");
        let current = if pid != 0 {
            self.current_hero_by_pid.get(&pid).copied()
        } else {
            None
        };
        match current {
            Some(cur) => cur == id,
            None => self.tag_of(id, "ZONE") == Some("PLAY"),
        }
    }

    /// Which entities a [`ZERO_FILL_TAGS`] entry covers: attack on minions and weapons,
    /// cost on cards paid from hand, armor on heroes, quest progress once its goal is
    /// set, mana state, spell damage and its doubling on players.
    fn zero_fill_applies(&self, id: i64, tag: &str) -> bool {
        let card_type = self.tag_of(id, "CARDTYPE");
        match tag {
            "ATK" => matches!(card_type, Some("MINION" | "WEAPON")),
            "COST" => matches!(card_type, Some("MINION" | "SPELL" | "WEAPON" | "LOCATION")),
            "ARMOR" => card_type == Some("HERO"),
            "QUEST_PROGRESS" => self
                .tag_of(id, "QUEST_PROGRESS_TOTAL")
                .and_then(strict_int)
                .is_some_and(|n| n > 0),
            _ => self.player_id_of_entity(id) != 0,
        }
    }

    /// Writes the zeros the closing full definition left out, as if it had printed
    /// them. Before `GameType` battlegrounds cannot be ruled out, so they wait.
    fn fill_omitted_zero_tags(&mut self) {
        let Some(definition) = self.pending_entity.as_mut().filter(|d| d.zero_fill) else {
            return;
        };
        definition.zero_fill = false;
        let (id, is_create, seen) = (
            definition.id,
            definition.is_create,
            definition.zero_fill_seen,
        );
        if self.is_bg() {
            return;
        }
        let omitted = zero_fill_tags(!seen)
            .filter(|tag| self.zero_fill_applies(id, tag))
            .fold(0, |bits, tag| bits | zero_fill_bit(tag));
        if omitted == 0 {
            return;
        }
        if self.meta.game_type.is_none() {
            self.zero_tag_definitions.push((id, omitted));
            return;
        }
        for tag in zero_fill_tags(omitted) {
            self.apply_tag(id, tag, "0", is_create, None);
        }
    }

    /// `GameType` arrived: the queued definitions get their zeros unless a tag was
    /// written since.
    fn fill_queued_zero_tags(&mut self) {
        let queued = std::mem::take(&mut self.zero_tag_definitions);
        if self.is_bg() {
            return;
        }
        for (id, omitted) in queued {
            for tag in zero_fill_tags(omitted) {
                if self.tag_of(id, tag).is_none() {
                    self.apply_tag(id, tag, "0", false, None);
                }
            }
        }
    }

    /// 按实体最终身份 / 区域过滤并发出战斗标签。
    fn emit_combat_tag(&mut self, id: i64, tag: &str, value: &str) {
        let card_type = self.tag_of(id, "CARDTYPE").unwrap_or("");
        let is_hero = card_type == "HERO";
        let is_minion = card_type == "MINION";
        let is_weapon = card_type == "WEAPON";
        let is_location = card_type == "LOCATION";
        let bg = self.is_bg();
        let zone = self.tag_of(id, "ZONE").unwrap_or("");
        if !bg && zone == "HAND" && tag == "ATK" {
            if is_minion || is_weapon {
                self.emit_entity_tag(id, tag, value);
            }
            return;
        }
        if !bg && crate::markers::is_entity_keyword(tag) {
            if zone == "HAND"
                || (zone == "PLAY"
                    && (is_minion
                        || is_weapon
                        || is_location
                        || (is_hero && self.is_constructed_current_hero(id))))
            {
                self.emit_entity_tag(id, tag, value);
            }
            return;
        }
        let constructed_play_minion = !bg && is_minion && zone == "PLAY";

        // HEALTH/ARMOR/DAMAGE：战棋英雄始终发出；构筑只发当前在场英雄（HERO_ENTITY / PLAY）。
        // 战棋随从也发出（战斗快照需要）；武器 / 地标的 HEALTH 与 DAMAGE 用于耐久；构筑 PLAY 随从用于场面攻血。
        if tag == "HEALTH" || tag == "ARMOR" || tag == "DAMAGE" {
            if is_hero {
                if !bg && !self.is_constructed_current_hero(id) {
                    return;
                }
            } else if !(bg && is_minion && tag != "ARMOR")
                && !(tag == "DAMAGE" && is_weapon)
                && !((is_weapon || is_location) && zone == "PLAY" && tag != "ARMOR")
                && !(constructed_play_minion && tag != "ARMOR")
            {
                return;
            }
        } else if tag == "ATK" {
            if bg {
                if !is_minion {
                    return;
                }
            } else {
                if !is_minion && !is_hero && !is_weapon {
                    return;
                }
                if zone != "PLAY" {
                    return;
                }
            }
        } else {
            // 其余战斗关键字：战棋随从；构筑仅 PLAY 区（入场序展示嘲讽 / 圣盾）
            if !is_minion {
                return;
            }
            if !bg && zone != "PLAY" {
                return;
            }
        }
        self.emit_entity_tag(id, tag, value);
    }

    /// `Meta=DAMAGE` 给出的「实体受到 X 点伤害」语义事件（构筑奥秘助手的伤害维度）。
    ///
    /// 元数据的量含护甲吸收的部分，后续生命标签不得重复计数。
    /// 归因：栈顶必须是 ATTACK 块本身，受击者必须是该块当前目标。
    /// `single`：元数据包只列了这一个目标，紧接着的护甲新值才能归给它。
    fn emit_damage_taken(&mut self, id: i64, amount: i64, single: bool) {
        if amount <= 0
            || self.is_bg()
            || self.play_stack.iter().any(|b| b.block_type == "GAME_RESET")
        {
            return;
        }
        let card_type = self.tag_of(id, "CARDTYPE").map(str::to_owned);
        let is_hero = card_type.as_deref() == Some("HERO");
        if is_hero && !self.is_constructed_current_hero(id) {
            return;
        }
        let mut attacker: Option<i64> = None;
        if let Some(top) = self.play_stack.last() {
            if top.block_type == "ATTACK"
                && top.target_entity_id == Some(id)
                && top.entity_id > 0
                && self.entities.contains_key(&top.entity_id)
            {
                attacker = Some(top.entity_id);
            }
        }
        if !is_hero && !(card_type.as_deref() == Some("MINION") && attacker.is_some()) {
            return;
        }
        let (attacker_entity_id, attacker_controller, attacker_is_minion) = match attacker {
            Some(a) => (
                Some(a),
                Some(self.tag_int(a, "CONTROLLER")),
                self.tag_of(a, "CARDTYPE").map(|ct| ct == "MINION"),
            ),
            None => (None, None, None),
        };
        let armor = if is_hero {
            self.tag_of(id, "ARMOR").and_then(strict_int)
        } else {
            Some(0)
        };
        let ev = PowerEvent::Damage {
            entity_id: id,
            controller: self.tag_int(id, "CONTROLLER"),
            card_id: self.card_id_of(id),
            is_hero,
            amount,
            armor_absorbed: armor.filter(|a| *a == 0),
            attacker_entity_id,
            attacker_controller,
            attacker_is_minion,
        };
        match armor {
            Some(before) if before > 0 && single => self.armor_damage = Some((ev, before)),
            _ => self.emit(ev),
        }
    }

    /// 护甲为正的英雄受伤后，客户端紧接着 `Meta=DAMAGE` 写该英雄的 ARMOR 新值。下一条 Power 行
    /// 正是它、且降量不超过伤害量时才算这次的吸收量；否则吸收量不明。事件在这一行的其他事件之前
    /// 发出，顺序与不等配对时相同。
    fn settle_armor_damage(&mut self, line: &str) {
        let Some((mut ev, before)) = self.armor_damage.take() else {
            return;
        };
        if let PowerEvent::Damage {
            entity_id,
            amount,
            armor_absorbed,
            ..
        } = &mut ev
        {
            *armor_absorbed = RE_TAG_CHANGE
                .captures(line)
                .filter(|m| &m[2] == "ARMOR" && Self::ref_entity_id(&m[1]) == Some(*entity_id))
                .and_then(|m| strict_int(&m[3]))
                .filter(|after| *after >= 0)
                .and_then(|after| before.checked_sub(after))
                .filter(|absorbed| (1..=*amount).contains(absorbed));
        }
        self.emit(ev);
    }

    /// 构筑实体入场或在场换身份后，用缓存值初始化场上状态：先补发费用与站位，再按卡牌类型补发
    /// 随从攻 / 血 / 伤害（`skip` 为本块已发出的随从标签）或武器 / 地标的耐久与冷却（不看 `skip`），
    /// 最后补发关键词。手牌只转发攻击力与关键词，血量 / 伤害等在入场前 tracker 拿不到。
    fn emit_cached_constructed_play_combat(&mut self, id: i64, skip: &[String]) {
        if self.is_bg() {
            return;
        }
        // Identity publication clears the old cost. Republish the actual cached tag
        // afterwards, including hand-to-board cost changes; printed cost is no substitute.
        self.emit_cached_cost(id);
        if let Some(value) = self.tag_of(id, "ZONE_POSITION").map(str::to_owned) {
            self.emit_entity_tag(id, "ZONE_POSITION", &value);
        }
        let card_type = self.tag_of(id, "CARDTYPE");
        let tags = constructed_play_tags(card_type);
        let effect = matches!(card_type, Some("WEAPON" | "LOCATION"));
        for tag in tags {
            if !effect && skip.iter().any(|s| s == tag) {
                continue;
            }
            if let Some(value) = self.tag_of(id, tag).map(str::to_owned) {
                if effect {
                    self.emit_entity_tag(id, tag, &value);
                } else {
                    self.emit_combat_tag(id, tag, &value);
                }
            }
        }
        self.emit_cached_keywords(id);
    }

    fn emit_cached_keywords(&mut self, id: i64) {
        if self.is_bg() {
            return;
        }
        // Publish after zone/reveal. Silence first, then actual current grants, regardless
        // of definition tag order (a silenced entity can subsequently gain new keywords).
        for tag in ["SILENCED", "FROZEN", "VENOMOUS"].into_iter().chain(
            hm_contract::types::TRACKED_MECHANICS
                .iter()
                .map(|m| m.as_str()),
        ) {
            if let Some(value) = self.tag_of(id, tag).map(str::to_owned) {
                self.emit_combat_tag(id, tag, &value);
            }
        }
    }

    fn emit_cached_cost(&mut self, id: i64) {
        if let Some(value) = self.tag_of(id, "COST").map(str::to_owned) {
            self.emit_entity_tag(id, "COST", &value);
        }
    }

    fn emit_cached_hand_state(&mut self, id: i64) {
        if self.tag_of(id, "ZONE") != Some("HAND") {
            return;
        }
        self.emit_cached_cost(id);
        if !self.is_bg() {
            if let Some(value) = self.tag_of(id, "ATK").map(str::to_owned) {
                self.emit_combat_tag(id, "ATK", &value);
            }
        }
        self.emit_cached_keywords(id);
    }

    fn emit_hero(&mut self, player_id: i64, hero_entity_id: i64, hero_card_id: &str) {
        if self.hero_emitted.contains(&player_id) {
            return;
        }
        self.hero_emitted.insert(player_id);
        // 英雄实体自己的 CLASS 标签：卡库还没收录的新英雄皮肤靠它定职业。
        // NEUTRAL（战棋英雄）不转发——与「没有这个标签」同义
        let card_class = self
            .tag_by_alias(hero_entity_id, &CLASS_ALIASES)
            .and_then(crate::cards_db::card_class_code)
            .and_then(crate::cards_db::card_class_name)
            .filter(|name| *name != "NEUTRAL")
            .map(str::to_owned);
        self.emit(PowerEvent::Hero {
            player_id,
            hero_card_id: hero_card_id.to_owned(),
            card_class,
        });
    }

    fn emit_turn(&mut self) {
        self.emit(PowerEvent::Turn {
            turn: self.last_turn,
            current_player_id: self.current_player_id,
        });
    }

    fn emit_zone_change(
        &mut self,
        id: i64,
        from: &str,
        to: &str,
        from_controller: Option<i64>,
        identity_changed: bool,
        synthesized_snapshot: bool,
    ) {
        let controller = self.tag_int(id, "CONTROLLER");
        let being_played = self
            .play_stack
            .iter()
            .any(|b| b.block_type == "PLAY" && b.entity_id == id);
        let ZoneObservation {
            creator_card_id,
            creator_dbf_id,
            block_ctx,
        } = self
            .emit_observed
            .take()
            .unwrap_or_else(|| self.zone_observation(id));
        // 触发揭示 vs 被摧毁：离开 SECRET 区且处于该奥秘自己的 TRIGGER 块内才算触发
        // （照明弹 / 秘法吞噬者的摧毁走 POWER 块，不应作废其他奥秘的排除）
        let secret_triggered = from == "SECRET"
            && to != "SECRET"
            && self
                .play_stack
                .iter()
                .any(|b| b.block_type == "TRIGGER" && b.entity_id == id);
        if let Some(seq) = block_ctx.first_play_zone_seq.map(NonZeroI64::get) {
            if let Some(frame) = self.play_stack.iter_mut().find(|b| b.seq == seq) {
                frame.payment_published = true;
                if let (Some(payer), Some(order)) = (
                    block_ctx.play_payer_entity.map(NonZeroI64::get),
                    block_ctx.play_payment_order.map(NonZeroU64::get),
                ) {
                    if from != "PLAY"
                        && block_ctx.play_payment == Some(2)
                        && self
                            .last_two_mana_payment
                            .get(&payer)
                            .is_none_or(|last| order >= last.0)
                    {
                        self.last_two_mana_payment
                            .insert(payer, (order, frame.seq, block_ctx.play_payer_cancelled));
                    }
                }
            }
        }
        let ev = PowerEvent::Zone {
            entity_id: id,
            card_id: self.card_id_of(id),
            controller,
            from: from.to_owned(),
            to: to.to_owned(),
            during_mulligan: self.mulligan_phase,
            being_played,
            setup_phase: self.setup_phase,
            premium: self.tag_of(id, "PREMIUM").map_or(0, int_or_zero),
            creator_card_id,
            creator_dbf_id,
            from_controller: from_controller.filter(|fc| *fc != 0 && *fc != controller),
            secret_triggered,
            dormant: self.tag_of(id, "DORMANT") == Some("1"),
            deathrattle: self.tag_of(id, "DEATHRATTLE") == Some("1"),
            reborn: self.tag_of(id, "REBORN") == Some("1"),
            card_type: self.tag_opt(id, "CARDTYPE"),
            identity_changed,
            synthesized_snapshot,
            secret_triggered_in_play: std::mem::take(&mut self.emit_secret_triggered_in_play),
            block_ctx,
        };
        self.emit(ev);
        self.emit_counts();
        if to == "SECRET" {
            self.emit_secret_entry_tags(id);
        }
    }

    /// 亚煞极取实际资源增量，减费/血量代付/触发施放都不能用印刷 COST 估算。
    /// 主源：HDT CounterSystem/Counters/ManaSpentOnMinionsThisGameCounter.cs @ 555499e。
    fn note_play_payment(&mut self, id: i64, value: i64, old: Option<&str>) {
        let player_id = self.player_id_of_entity(id);
        let spent = value.saturating_sub(old.map_or(0, int_or_zero));
        let counted_card = !self.is_bg()
            && self
                .play_stack
                .last()
                .is_some_and(|b| self.tag_of(b.entity_id, "CARDTYPE") != Some("HERO_POWER"));
        if let Some(frame) = self.play_stack.last_mut().filter(|b| {
            b.block_type == "PLAY" && b.actor_controller == player_id && player_id != 0 && spent > 0
        }) {
            let total = frame.payment.map_or(0, |(_, _, n)| n).saturating_add(spent);
            frame.payment = Some((player_id, id, total));
            if counted_card && total == 2 && frame.payment_order.is_none() {
                self.two_mana_payment_order = self.two_mana_payment_order.saturating_add(1);
                let order = self.two_mana_payment_order;
                frame.payment_order = Some(order);
            }
        }
    }

    /// CREATOR 标签值为创建者实体 id，解析其 cardId；CREATOR_DBID 直接透传 dbfId。
    fn zone_observation(&mut self, id: i64) -> ZoneObservation {
        let observed = ZoneObservation {
            creator_card_id: self.creator_card_id_of(id),
            creator_dbf_id: self.tag_of(id, "CREATOR_DBID").and_then(int_or_none),
            block_ctx: self.zone_block_ctx(id),
        };
        if let Some(seq) = observed.block_ctx.first_play_zone_seq.map(NonZeroI64::get) {
            if let Some(frame) = self.play_stack.iter_mut().find(|b| b.seq == seq) {
                frame.first_zone_payment = Some(observed.block_ctx.play_payment);
            }
        }
        observed
    }

    /// 这次区移动所在的块上下文：最内层块的序号与发起方、
    /// CREATOR 的控制者、是否在 GAME_RESET 块内、抽牌来源、最内层 POWER / TRIGGER 块的发起实体；
    /// 构筑另带本实体 PLAY 的目标观测、目标实体、到此刻为止的实付法力与来源事实。
    fn zone_block_ctx(&self, id: i64) -> ZoneBlockCtx {
        let top = self.play_stack.last();
        let creator_eid = self.tag_int(id, "CREATOR");
        let own_play = self
            .play_stack
            .iter()
            .rfind(|b| b.block_type == "PLAY" && b.entity_id == id);
        let (play_target, play_target_entity, play_payment, origin) = if self.is_bg() {
            (
                crate::events::PlayTargetObservation::default(),
                None,
                None,
                None,
            )
        } else {
            (
                own_play.map(|b| b.play_target.clone()).unwrap_or_default(),
                own_play
                    .and_then(|b| b.target_entity_id)
                    .filter(|target| *target > 0),
                own_play.and_then(|b| b.payment).map(|(_, _, spent)| spent),
                self.origin_observation(id).map(Box::new),
            )
        };
        let effect_block = self
            .play_stack
            .iter()
            .rev()
            .find(|b| matches!(b.block_type.as_str(), "POWER" | "TRIGGER"));
        ZoneBlockCtx {
            block_seq: top.map(|b| b.seq),
            block_controller: top.map_or(0, |b| b.actor_controller),
            creator_controller: if creator_eid > 0 && self.entities.contains_key(&creator_eid) {
                self.controller_of(creator_eid)
            } else {
                0
            },
            in_game_reset: self.play_stack.iter().any(|b| b.block_type == "GAME_RESET"),
            play_target,
            play_target_entity,
            play_payment,
            first_play_zone_seq: if self.is_bg() {
                None
            } else {
                own_play
                    .filter(|b| b.first_zone_payment.is_none())
                    .and_then(|b| NonZeroI64::new(b.seq))
            },
            play_payer_entity: if self.is_bg() {
                None
            } else {
                own_play
                    .and_then(|b| b.payment)
                    .map(|(_, payer, _)| payer)
                    .filter(|payer| *payer > 0)
                    .and_then(NonZeroI64::new)
            },
            play_payment_order: if self.is_bg() {
                None
            } else {
                own_play
                    .and_then(|b| b.payment_order)
                    .and_then(NonZeroU64::new)
            },
            play_payer_cancelled: !self.is_bg() && own_play.is_some_and(|b| b.payment_cancelled),
            origin,
            draw_source_card_id: effect_block.filter(|b| b.entity_id != id).and_then(|b| {
                let card_id = self.card_id_of(b.entity_id);
                let card_type = self.tag_of(b.entity_id, "CARDTYPE");
                (!card_id.is_empty() && !matches!(card_type, Some("HERO" | "PLAYER" | "GAME")))
                    .then_some(card_id)
            }),
            block_source_entity: effect_block.map(|b| b.entity_id).filter(|actor| *actor > 0),
        }
    }

    /// Keep provenance-only aliases separate from the existing serialized
    /// creator events. Alias changes and explicit zeroes replace the same fact.
    /// `initial_controller` is written only when the definition closes.
    fn note_origin_tag(&mut self, id: i64, tag: &str, value: &str) {
        use crate::events::{EntityOriginObservation, OriginCreator};
        let note: fn(&mut EntityOriginObservation, Option<i64>) = match tag {
            "CREATOR" | "313" => |origin, value| {
                origin.creator = value.map(|entity_id| OriginCreator {
                    entity_id,
                    ..Default::default()
                });
            },
            "DISPLAYED_CREATOR" | "385" => |origin, value| {
                origin.displayed_creator = value.map(|entity_id| OriginCreator {
                    entity_id,
                    ..Default::default()
                });
            },
            "TRANSFORMED_FROM_CARD" | "435" => |origin, value| {
                origin.transformed_from_card = value;
                origin.identity_changed |= value.is_some_and(|v| v > 0);
            },
            "FORGED" | "3011" => |origin, value| {
                origin.forged = match value {
                    Some(0) => Some(false),
                    Some(1) => Some(true),
                    _ => None,
                };
            },
            // 其余标签不碰实体：`entity_mut` 会把仍与动作检查点共享的实体复制一份
            _ => return,
        };
        let Some(current) = self.entities.get(&id).map(|e| &e.origin) else {
            return;
        };
        let mut next = current.clone();
        note(&mut next, js_parse_int(value));
        if next == *current {
            return;
        }
        if let Some(entity) = self.entity_mut(id) {
            entity.origin = next;
        }
    }

    fn origin_observation(&self, id: i64) -> Option<crate::events::EntityOriginObservation> {
        let mut origin = self.entities.get(&id)?.origin.clone();
        origin.creator = origin.creator.map(|c| self.origin_creator(c.entity_id));
        origin.displayed_creator = origin
            .displayed_creator
            .map(|c| self.origin_creator(c.entity_id));
        Some(origin)
    }

    fn origin_creator(&self, entity_id: i64) -> crate::events::OriginCreator {
        if entity_id <= 0 {
            return crate::events::OriginCreator {
                entity_id,
                ..Default::default()
            };
        }
        crate::events::OriginCreator {
            entity_id,
            card_id: self.card_id_of(entity_id),
            card_type: if entity_id == self.game_entity_id {
                Some("GAME".into())
            } else {
                self.tag_opt(entity_id, "CARDTYPE")
            },
            zone: self.tag_str(entity_id, "ZONE"),
            controller: self.controller_of(entity_id),
        }
    }

    fn observe_play_target(&self, id: i64) -> crate::events::PlayTarget {
        use crate::events::PlayTarget;
        if id == 0 {
            return PlayTarget::NoTarget;
        }
        match self.tag_of(id, "CARDTYPE") {
            Some(card_type @ ("HERO" | "MINION")) if self.controller_of(id) > 0 => {
                PlayTarget::Character {
                    controller: self.controller_of(id),
                    minion: card_type == "MINION",
                }
            }
            Some(
                "SPELL" | "WEAPON" | "LOCATION" | "HERO_POWER" | "ENCHANTMENT" | "GAME" | "PLAYER",
            ) => PlayTarget::NonCharacter {
                controller: self.controller_of(id),
            },
            _ => PlayTarget::Unknown,
        }
    }

    fn note_play_target(&mut self, source: i64, value: &str) {
        let target = strict_int(value).filter(|id| *id >= 0);
        let observed = target
            .map(|id| self.observe_play_target(id))
            .unwrap_or_default();
        let Some(frame) = self
            .play_stack
            .iter_mut()
            .rfind(|b| b.block_type == "PLAY" && b.entity_id == source)
        else {
            return;
        };
        // B001 keep_fill：只认 PLAY 首次正目标，之后的 CARD_TARGET 改写与清零一律忽略，
        // 这一点与 Firestone 19.3.2 一致。块头 `Target=0` 或缺省时允许第一次正 CARD_TARGET
        // 补全，是本仓库保留的口径（Firestone 只读 `parentAction.Target`）。
        // 块头 `Target=0` 且尚未补到正目标时，畸形值会把本次目标定为未知并停止补全。
        // 块头缺省时，畸形值与已有 `None` 同值早退，之后的正目标仍可补全。
        if frame.play_target_conflicted || frame.target_entity_id == target {
            return;
        }
        if frame.target_entity_id.is_some_and(|id| id > 0) {
            return;
        }
        if target.is_none() {
            frame.play_target.set(crate::events::PlayTarget::Unknown);
            frame.play_target_conflicted = true;
            return;
        }
        if target.is_some_and(|id| id > 0) {
            frame.target_entity_id = target;
            frame.play_target.set(observed);
        }
    }

    /// 实体若是某个进行中 PLAY 块的发起者，返回该块开始时的控制者（最内层那个；0 视为未知）。
    fn play_actor_controller(&self, id: i64) -> Option<i64> {
        self.play_stack
            .iter()
            .rev()
            .find(|b| b.block_type == "PLAY" && b.entity_id == id)
            .map(|b| b.actor_controller)
            .filter(|c| *c != 0)
    }

    /// PLAY 块结束：被压住的手牌换控若到块尾都没有移区，按原样补发。
    fn release_suppressed_play_ctrl(&mut self) {
        let Some(actor) = self.play_stack.last().map(|b| b.entity_id) else {
            return;
        };
        let Some(c) = self.suppressed_play_ctrl.shift_remove(&actor) else {
            return;
        };
        if !self.entities.contains_key(&actor) {
            return;
        }
        let ev = PowerEvent::ControlChange {
            entity_id: actor,
            card_id: self.card_id_of(actor),
            from_controller: c.from,
            to_controller: c.to,
            zone: self.tag_str(actor, "ZONE"),
        };
        self.emit(ev);
        self.emit_counts();
    }

    /// 奥秘入区后补发它的 `CLASS` 与（已带锁时的）`SECRET_LOCKED`。
    ///
    /// 两者都写在 FULL_ENTITY 定义块里、先于延迟到块尾的 Zone 事件就位；跟在 Zone 之后发，
    /// tracker 收到时奥秘已经在 `active_secrets` 里。
    fn emit_secret_entry_tags(&mut self, id: i64) {
        self.emit_secret_class(id);
        if let Some(v) = self.tag_by_alias(id, &SECRET_LOCKED_ALIASES) {
            if v != "0" {
                let v = v.to_owned();
                self.emit_named_entity_tag(id, "SECRET_LOCKED", &v);
            }
        }
    }

    /// SECRET 区实体的职业（`EntityTag { tag: "CLASS", value: CardClass 数值码 }`）。
    fn emit_secret_class(&mut self, id: i64) {
        let code = self
            .tag_by_alias(id, &CLASS_ALIASES)
            .and_then(crate::cards_db::card_class_code);
        if let Some(code) = code {
            self.emit_named_entity_tag(id, "CLASS", &code.to_string());
        }
    }

    /// 以规范名转发实体标签（日志里可能是数值写法，tracker 只认名字）。
    /// The first Zone keeps its observed payment even if a later tag increases the frame total.
    /// Before that Zone exists, a provisional total of two can still receive a payer cancellation.
    fn pending_two_mana_payment(&self, frame: &PlayFrame) -> bool {
        if frame.payment_published {
            return false;
        }
        match frame.first_zone_payment {
            Some(payment) => payment == Some(2),
            None => frame.payment.is_some_and(|(_, _, amount)| amount == 2),
        }
    }

    /// Select one still-applicable pending payment or the latest published/consumed payment.
    fn note_pending_two_mana_cancel(&mut self, payer: i64, tag: &str, value: &str) -> bool {
        if self.is_bg() || tag != "COUNTER" || strict_int(value).is_none_or(|n| n <= 0) {
            return false;
        }
        let mut latest = self.last_two_mana_payment.get(&payer).copied();
        for frame in &self.play_stack {
            let Some(order) = frame.payment_order else {
                continue;
            };
            if frame.payment.is_some_and(|(_, entity, _)| entity == payer)
                && self.pending_two_mana_payment(frame)
                && latest.is_none_or(|last| order > last.0)
            {
                latest = Some((order, frame.seq, frame.payment_cancelled));
            }
        }
        let Some((order, seq, cancelled_pending)) = latest else {
            return false;
        };
        // A consumed target stays a barrier rather than falling back to an older payment.
        if cancelled_pending {
            return true;
        }
        let Some(at) = self.play_stack.iter().position(|frame| frame.seq == seq) else {
            return false;
        };
        if !self.pending_two_mana_payment(&self.play_stack[at]) {
            return false;
        }
        self.play_stack[at].payment_cancelled = true;
        for pending in &mut self.pending_play_zones {
            let ctx = &mut pending.observed.block_ctx;
            if pending.block_seq == seq
                && ctx.play_payment_order.map(NonZeroU64::get) == Some(order)
            {
                ctx.play_payer_cancelled = true;
            }
        }
        self.last_two_mana_payment.insert(payer, (order, seq, true));
        true
    }

    fn emit_named_entity_tag(&mut self, id: i64, name: &str, value: &str) {
        let pending_two_mana_cancelled = self.note_pending_two_mana_cancel(id, name, value);
        let ev = PowerEvent::EntityTag {
            pending_two_mana_cancelled,
            entity_id: id,
            controller: self.tag_int(id, "CONTROLLER"),
            card_id: self.card_id_of(id),
            tag: name.to_owned(),
            value: int_or_zero(value),
            card_type: self.tag_opt(id, "CARDTYPE"),
            zone: self.tag_opt(id, "ZONE"),
        };
        self.emit(ev);
    }

    /// 记一条一次性诊断（有界，见 `diag_notes`）。
    fn push_diag_note(&mut self, note: String) {
        if self.diag_notes.len() >= UNRECORDED_NOTES_MAX {
            self.diag_notes.remove(0);
        }
        self.diag_notes.push(note);
    }

    /// 37.0 标签的转发（`name` 已是 [`be_tag_name`] 给的规范名）。
    ///
    /// | 标签 | 转发 | 用途 |
    /// | --- | --- | --- |
    /// | `TITAN_ABILITY_USED_1..3`（3140–3142，新名 `ACTIVATABLE_MINION_ABILITY_USED_1..3`）、`ACTIVATABLE_MINION_ABILITY_USED_4`（4790） | `EntityTag` | 泰坦 / 古神已用技能 |
    /// | `CTHUN_ABILITY1..4_USED`（4527 / 4760 / 4769 / 4770） | `PlayerTag`（玩家实体优先，CONTROLLER 兜底：也兼容挂在克苏恩实体上） | 克苏恩技能计数 |
    /// | `CRAFTABLE_FIRST_HALF_DBID` / `CRAFTABLE_SECOND_HALF_DBID` / `ASSEMBLE_TARGET` / `ASSEMBLED_MINION`（4572 / 4573 / 4694 / 4957） | `EntityTag` | 拼装随从显示名 |
    fn forward_be_tag(&mut self, id: i64, name: &'static str, value: &str) {
        if matches!(
            name,
            "CRAFTABLE_FIRST_HALF_DBID" | "CRAFTABLE_SECOND_HALF_DBID"
        ) && self.is_entity_definition(id)
        {
            return;
        }
        if name.starts_with("CTHUN_ABILITY") {
            let mut pid = self.player_id_of_entity(id);
            if pid == 0 {
                pid = self.tag_int(id, "CONTROLLER");
            }
            if pid != 0 {
                self.emit(PowerEvent::PlayerTag {
                    player_id: pid,
                    tag: name.to_owned(),
                    value: int_or_zero(value),
                });
            }
            return;
        }
        self.emit_named_entity_tag(id, name, value);
        if matches!(name, "CRAFTABLE_SECOND_HALF_DBID" | "ASSEMBLED_MINION") {
            self.note_assembled(id);
        }
    }

    /// 新标签形态诊断：4500–5000 区间的新标签按数字收到、且本局没按名字收到过时记一次（每局每标签一次），
    /// 用来确认 37.0 客户端把它们打印成名字还是数字。
    fn note_be_tag_form(&mut self, id: i64, raw: &str, name: &'static str) {
        if !raw.starts_with(|c: char| c.is_ascii_digit()) {
            self.be_named_seen.insert(name);
            return;
        }
        let in_range = raw.parse::<i64>().is_ok_and(|n| (4500..=5000).contains(&n));
        if !in_range || self.be_named_seen.contains(name) || !self.be_numeric_noted.insert(name) {
            return;
        }
        let card_id = self.card_id_of(id);
        self.push_diag_note(format!(
            "新标签按数字收到：tag={raw} 记作 {name}（实体 {id} 卡号 {card_id}）"
        ));
    }

    /// 拼装随从诊断：第一次带上后半 dbf 或 `ASSEMBLED_MINION` 时记一行（每局至多 [`ASSEMBLE_NOTES_MAX`] 个实体），
    /// 记录两半与目标，供实际候选 / 成品时序校准（1 是选择哨兵，>1 是来源 dbf）。
    fn note_assembled(&mut self, id: i64) {
        if self.assemble_noted.len() >= ASSEMBLE_NOTES_MAX || !self.assemble_noted.insert(id) {
            return;
        }
        let get = |aliases: &[&str]| self.tag_by_alias(id, aliases).unwrap_or("?").to_owned();
        let [first, second] = CRAFTABLE_HALF_TAGS.map(|half| get(&[half]));
        let target = get(&["ASSEMBLE_TARGET", "4694"]);
        let assembled = get(&["ASSEMBLED_MINION", "4957"]);
        let creator = get(&["CREATOR", "313"]);
        let card_id = self.card_id_of(id);
        self.push_diag_note(format!(
            "拼装随从：实体 {id} 卡号 {card_id} 前半 dbf {first} 后半 dbf {second} 来源 {creator}（ASSEMBLE_TARGET={target}，ASSEMBLED_MINION={assembled}）"
        ));
    }

    /// 同一标签的名字 / 数值两种写法里，实体上实际存着的那个值。
    fn tag_by_alias(&self, id: i64, aliases: &[&str]) -> Option<&str> {
        aliases.iter().find_map(|a| self.tag_of(id, a))
    }

    /// 实体是任务 / 支线任务 / 任务线（它们也住在 SECRET 区）。
    fn is_quest_entity(&self, id: i64) -> bool {
        QUEST_TAG_ALIASES
            .iter()
            .any(|a| self.tag_of(id, a).is_some_and(|v| v != "0"))
    }

    /// 奥秘职业 / 锁定、反制、预备、兆示等转发标签；认领了（无论是否发出事件）返回 `true`。
    ///
    /// | 标签 | 转发 | 用途 |
    /// | --- | --- | --- |
    /// | `CLASS`（199） | SECRET 区实体的实体定义块外变更（入区时另由 [`Self::emit_secret_entry_tags`] 发） | 奥秘按职业取池 |
    /// | `SECRET_LOCKED`（2676） | 实体定义块外变更 | 锁定期间不排除 |
    /// | `CANT_PLAY`（231，仅构筑）；兼容旧输入 `COUNTER`（340） | 实体定义块外变更，规范为 COUNTER | 转发规范化的反制状态供 tracker 消费 |
    /// | `PREPARE` / `PREPARE_REVEALED`（4354 / 4459） | 手牌实体的实体定义块外变更 | 对手手牌「已预备」 |
    /// | `HERALD_COLOSSAL_AMOUNT`（4327） | 玩家计数（`PlayerTag`，CONTROLLER 兜底） | 兆示层数 |
    /// | `3527` | 同 `IMBUES_THIS_GAME`（HDT 按数值读灌注计数） | 灌注计数的数值写法 |
    fn forward_secret_and_counter_tag(&mut self, id: i64, tag: &str, value: &str) -> bool {
        let Some(name) = wp1c_tag_name(tag) else {
            return false;
        };
        let in_def = self.is_entity_definition(id);
        match name {
            "IMBUES_THIS_GAME" | "HERALD_COLOSSAL_AMOUNT" => {
                let mut pid = self.player_id_of_entity(id);
                if pid == 0 {
                    pid = self.tag_int(id, "CONTROLLER");
                }
                if pid != 0 {
                    self.emit(PowerEvent::PlayerTag {
                        player_id: pid,
                        tag: name.to_owned(),
                        value: int_or_zero(value),
                    });
                }
            }
            "CLASS" => {
                if !in_def && self.tag_of(id, "ZONE") == Some("SECRET") {
                    self.emit_secret_class(id);
                }
            }
            "SECRET_LOCKED" | "COUNTER" => {
                if !in_def {
                    self.emit_named_entity_tag(id, name, value);
                }
            }
            _ => {
                // PREPARE / PREPARE_REVEALED：只看手牌里的实体定义块外变更（定义块里的初值不是「预备」动作）
                if !in_def && self.tag_of(id, "ZONE") == Some("HAND") {
                    self.emit_named_entity_tag(id, name, value);
                }
            }
        }
        true
    }

    /// `BLOCK_END`：构筑只发出属于当前结束块的区移动。没有挂起移动的嵌套 PLAY
    /// （或已因再次移区提前发出的内层）不能消费外层尚待奥秘结算的移动。
    /// 战棋保持按栈弹出最近一条：真实战棋日志会漏掉外层 PLAY 的 `BLOCK_END`（139963）。
    fn flush_pending_play_zone(&mut self) {
        let at = if self.is_bg() {
            self.pending_play_zones.len().checked_sub(1)
        } else {
            let Some(seq) = self.play_stack.last().map(|b| b.seq) else {
                return;
            };
            self.pending_play_zones
                .iter()
                .position(|p| p.block_seq == seq)
        };
        if let Some(at) = at {
            let pending = self.pending_play_zones.remove(at);
            self.emit_pending_play_zone(Some(pending));
        }
    }

    /// 同一实体再次移区前先把它自己的挂起发掉，不动栈里别人的。
    fn flush_pending_play_zone_for(&mut self, entity_id: i64) {
        let Some(at) = self
            .pending_play_zones
            .iter()
            .position(|item| item.entity_id == entity_id)
        else {
            return;
        };
        let pending = self.pending_play_zones.remove(at);
        self.emit_pending_play_zone(Some(pending));
    }

    fn emit_pending_play_zone(&mut self, pending: Option<PendingPlayZone>) {
        let Some(pending) = pending else { return };
        if !self.entities.contains_key(&pending.entity_id) {
            return;
        }
        self.emit_secret_triggered_in_play = pending.secret_triggered_in_play;
        if let Some(cost) = pending.cost {
            self.emit_entity_tag(pending.entity_id, "COST", &cost.to_string());
        }
        self.emit_observed = Some(pending.observed);
        self.emit_zone_change(
            pending.entity_id,
            &pending.from,
            &pending.to,
            pending.from_controller,
            false,
            false,
        );
        if pending.reveal {
            self.emit_reveal(
                pending.entity_id,
                &pending.to,
                false,
                crate::events::LiveDeckReveal::None,
            );
        }
        if pending.to == "PLAY" {
            self.emit_cached_constructed_play_combat(pending.entity_id, &[]);
        }
        if pending.to == "HAND" {
            self.emit_cached_hand_state(pending.entity_id);
        }
    }

    /// 以实体当前身份发出揭示；`zone` 是揭示时所在的区（推迟的打出可能已经再次移区）。
    fn emit_reveal(
        &mut self,
        id: i64,
        zone: &str,
        identity_changed: bool,
        deck_observation: crate::events::LiveDeckReveal,
    ) {
        let ev = PowerEvent::Reveal {
            deck_observation,
            entity_id: id,
            card_id: self.card_id_of(id),
            controller: self.tag_int(id, "CONTROLLER"),
            zone: zone.to_owned(),
            premium: self.tag_of(id, "PREMIUM").map_or(0, int_or_zero),
            identity_changed: if identity_changed { Some(true) } else { None },
            creator_dbf_id: self.tag_of(id, "CREATOR_DBID").and_then(int_or_none),
            creator_card_id: self.creator_card_id_of(id),
        };
        self.emit(ev);
    }

    /* -------------------------------------------------- 定义块收尾 */

    fn is_entity_definition(&self, id: i64) -> bool {
        self.pending_entity.as_ref().is_some_and(|d| d.id == id)
    }

    fn note_controller_counter(&mut self, id: i64, tag: &str, value: &str) {
        let Some(value) = strict_int(value).filter(|v| *v > 0) else {
            return;
        };
        if let Some(definition) = self.pending_entity.as_mut().filter(|d| d.id == id) {
            definition.controller_counters.retain(|(t, _)| t != tag);
            definition.controller_counters.push((tag.to_owned(), value));
        } else {
            self.forward_controller_counter(id, tag, value);
        }
    }

    /// 玩家实体优先、CONTROLLER 兜底；0 也是有效观测（HDT 不跳过 0），读不成非负整数就不发。
    fn forward_asteroid_extra_damage(&mut self, id: i64, value: &str) {
        let mut pid = self.player_id_of_entity(id);
        if pid == 0 {
            pid = self.tag_int(id, "CONTROLLER");
        }
        if let Some(value) = strict_int(value).filter(|n| pid != 0 && *n >= 0) {
            self.emit(PowerEvent::PlayerTag {
                player_id: pid,
                tag: "ASTEROID_EXTRA_DAMAGE".to_owned(),
                value,
            });
        }
    }

    /// 读不成整数就不发；不按卡过滤，哪些卡的数值有意义由 tracker 判断。
    fn forward_hidden_script_data(&mut self, id: i64, tag: &str, value: &str) {
        if strict_int(value).is_some() {
            self.emit_entity_tag(id, tag, value);
        }
    }

    /// Missing/invalid values cannot establish an unmodified baseline (e.g. a six-cost pool).
    fn forward_controller_counter(&mut self, id: i64, tag: &str, value: i64) {
        let player_id = self.tag_int(id, "CONTROLLER");
        if !self.is_bg() && player_id > 0 && value > 0 {
            self.emit(PowerEvent::PlayerTag {
                player_id,
                tag: tag.to_owned(),
                value,
            });
        }
    }

    /// 构筑模式按实体转发的标签：取值规则见
    /// [`constructed_entity_tag_value`]，读不成整数的都不发。定义块里的值等收尾、CONTROLLER 就位后再发
    /// （同 [`CONTROLLER_COUNTER_TAGS`]）。
    fn note_constructed_entity_tag(&mut self, id: i64, tag: &str, value: &str) {
        let Some(value) = constructed_entity_tag_value(tag, value) else {
            return;
        };
        if let Some(definition) = self.pending_entity.as_mut().filter(|d| d.id == id) {
            definition.entity_tags.retain(|(t, _)| t != tag);
            definition.entity_tags.push((tag.to_owned(), value));
        } else {
            self.forward_constructed_entity_tag(id, tag, value);
        }
    }

    /// 战棋不发：战棋里复生很多，用到这几个标签的牌只出现在构筑。
    fn forward_constructed_entity_tag(&mut self, id: i64, tag: &str, value: i64) {
        if !self.is_bg() {
            self.emit_entity_tag(id, tag, &value.to_string());
        }
    }

    fn close_pending(&mut self) {
        self.fill_omitted_zero_tags();
        let Some(PendingEntityDefinition {
            id,
            is_create,
            origin_fresh,
            synthesized_snapshot,
            live_deck_reveal,
            revealed,
            identity_changed,
            zone,
            ctrl,
            combat_tags,
            controller_counters,
            entity_tags,
            count_dirty,
            ..
        }) = self.pending_entity.take()
        else {
            return;
        };
        if !self.entities.contains_key(&id) {
            return;
        }
        if origin_fresh
            && !synthesized_snapshot
            && !self.synthesized_start
            && !self.resumed_from_snapshot
            && !self.play_stack.iter().any(|b| b.block_type == "GAME_RESET")
        {
            use crate::events::OriginDefinition;
            let definition = if self.setup_phase
                && self.tag_of(id, "ZONE") == Some("DECK")
                && self.play_stack.is_empty()
            {
                OriginDefinition::InitialDeckObserved
            } else if !self.setup_phase && !self.mulligan_phase {
                OriginDefinition::LiveCreationObserved
            } else {
                OriginDefinition::Unknown
            };
            let controller = self.controller_of(id);
            if let Some(entity) = self.entity_mut(id) {
                entity.origin.definition = definition;
                entity.origin.initial_controller = (definition != OriginDefinition::Unknown
                    && controller > 0)
                    .then_some(controller);
            }
        }
        for (tag, value) in controller_counters {
            self.forward_controller_counter(id, &tag, value);
        }
        for (tag, value) in entity_tags {
            self.forward_constructed_entity_tag(id, &tag, value);
        }
        let not_secret =
            self.tag_of(id, "CARDTYPE") == Some("ENCHANTMENT") || self.is_quest_entity(id);
        let card_id = self.card_id_of(id);
        for frame in self.play_stack.iter_mut().filter(|f| f.entity_id == id) {
            // 变形后的一切 SHOW 都只描述新身份，不能再回填原未知触发。
            frame.secret_identity_changed |= identity_changed;
            if frame.secret_identity_changed {
                continue;
            }
            if not_secret {
                frame.secret_trigger = None;
            } else if revealed {
                if let Some(card) = frame.secret_trigger.as_mut().filter(|c| c.is_empty()) {
                    card.clone_from(&card_id);
                }
            }
        }
        self.emit_secret_trigger(false);
        let combat_tags: Vec<String> = combat_tags.into_iter().collect();
        let deferred_play = !self.is_bg()
            && !identity_changed
            && !self.play_stack.iter().any(|b| b.block_type == "GAME_RESET")
            && zone.as_ref().is_some_and(|z| {
                z.from == "HAND" && self.defer_play_zone(id, &z.from, &z.to, revealed)
            });

        // CARDTYPE/ZONE/CONTROLLER 已齐。战斗 tag 必须在 zone 之前发出：
        // 战棋阵容快照在 CREATED→PLAY 时拷贝战斗缓存，后发会变成白板随从。
        for tag in &combat_tags {
            // 挂起的构筑入场在 Zone 后统一初始化，避免此处与收尾重复发标签。
            if deferred_play {
                continue;
            }
            if !self.is_bg()
                && (self.tag_of(id, "ZONE") == Some("HAND")
                    || crate::markers::is_entity_keyword(tag))
            {
                continue;
            }
            let Some(value) = self.tag_of(id, tag).map(str::to_owned) else {
                continue;
            };
            self.emit_combat_tag(id, tag, &value);
        }
        let attached = self.tag_of(id, "ATTACHED").map(str::to_owned);
        if let Some(attached) = attached.filter(|s| !s.is_empty()) {
            if self.tag_of(id, "CARDTYPE") == Some("ENCHANTMENT") {
                let ev = PowerEvent::EntityTag {
                    pending_two_mana_cancelled: false,
                    entity_id: id,
                    controller: self.tag_int(id, "CONTROLLER"),
                    card_id: self.card_id_of(id),
                    tag: "ATTACHED".to_owned(),
                    value: int_or_zero(&attached),
                    card_type: Some("ENCHANTMENT".to_owned()),
                    zone: None,
                };
                self.emit(ev);
            }
        }

        let mut entered_play = false;
        let mut counts_published = false;
        if is_create {
            let zone = self.tag_str(id, "ZONE");
            self.emit_zone_change(id, "CREATED", &zone, None, false, synthesized_snapshot);
            counts_published = true;
            entered_play = zone == "PLAY";
            self.emit_deck_effect_edge(id);
        }
        if let Some(z) = zone {
            // 同块换控已并入 zone 事件的 fromController，不另发 ControlChange。
            let from_controller = if z.from_controller != 0 {
                Some(z.from_controller)
            } else {
                None
            };
            if !deferred_play {
                self.flush_pending_play_zone_for(id);
                self.emit_zone_change(
                    id,
                    &z.from,
                    &z.to,
                    from_controller,
                    identity_changed,
                    synthesized_snapshot,
                );
            }
            counts_published = true;
            entered_play = z.to == "PLAY";
        } else if let Some(c) = ctrl {
            let ev = PowerEvent::ControlChange {
                entity_id: id,
                card_id: self.card_id_of(id),
                from_controller: c.from,
                to_controller: c.to,
                zone: self.tag_str(id, "ZONE"),
            };
            self.emit(ev);
            self.emit_counts();
            counts_published = true;
        }
        let live_deck_reveal = live_deck_reveal && self.tag_of(id, "ZONE") == Some("DECK");
        if revealed || live_deck_reveal {
            let controller = self.tag_int(id, "CONTROLLER");
            let zone = self.tag_str(id, "ZONE");
            // 本地玩家判定兜底（弱启发）与双名局交叉校验：调度阶段只有「我」的手牌会被揭示。
            // 观战时被揭示的是「被观战者」，故弱启发解析的 local 不可用于战绩
            self.note_setup_reveal(id, controller, &zone);
            // 推迟的打出：揭示必须晚于它的 Zone（tracker 按首次入场计召唤类计数），随挂起一起发
            if !deferred_play {
                let observation = match (live_deck_reveal, revealed) {
                    (true, true) => crate::events::LiveDeckReveal::Revealed,
                    (true, false) => crate::events::LiveDeckReveal::Confirmed,
                    (false, _) => crate::events::LiveDeckReveal::None,
                };
                self.emit_reveal(id, &zone, identity_changed, observation);
                if revealed {
                    self.emit_deck_effect_edge(id);
                }
            }
        }
        // 英雄实体揭示
        let hero_pid = self.hero_wanted.get(&id).copied().unwrap_or(0);
        let card_id = self.card_id_of(id);
        if hero_pid != 0 && !card_id.is_empty() {
            self.emit_hero(hero_pid, id, &card_id);
        }
        // 块内已发过的随从标签不重复；持续物在入场或场上换身份后才完成登记，
        // 其缓存属性需要在登记后补发，避免变形后的耐久 / 冷却被重建状态清空。
        if !deferred_play && (entered_play || self.tag_of(id, "ZONE") == Some("PLAY")) {
            self.emit_cached_constructed_play_combat(id, &combat_tags);
        }
        if self.tag_of(id, "ZONE") == Some("HAND") {
            self.emit_cached_hand_state(id);
        }
        if self.tag_of(id, "ZONE") == Some("DECK") && !self.is_bg() {
            self.emit_cached_cost(id);
        }
        // Identity/zone publication clears old assembly. Publish the new halves afterwards,
        // including SETASIDE choice entities and Rajh's HERO_POWER.
        for name in CRAFTABLE_HALF_TAGS {
            if let Some(value) = self.tag_of(id, name).map(str::to_owned) {
                self.forward_be_tag(id, name, &value);
            }
        }
        if count_dirty && !counts_published {
            self.emit_counts();
        }
    }

    /* -------------------------------------------------- 对局结束 */

    fn emit_game_over(&mut self, log_time: Option<&str>) {
        if self.game_over_emitted {
            return;
        }
        self.game_over_emitted = true;
        self.running = false;
        // 开局阶段内就终局（畸形 / 截断日志）：压着的 localPlayer 先于 gameOver 发出
        self.flush_deferred_local();

        // 双名局交叉校验冲突：调度期揭示证明本地是另一方，结果 / 姓名按证据方给（胜负不反转），
        // 但下游按 localPlayerId 记的牌不可信 → localResolved=false 不记战绩
        let local_pid = if self.local_conflict_pid != 0 {
            self.local_conflict_pid
        } else {
            self.local_player_id
        };
        let my_name = if local_pid != 0 {
            self.players.get(&local_pid).and_then(|p| p.name.clone())
        } else {
            None
        };
        let mut result = "UNKNOWN".to_owned();
        let mine = if local_pid != 0 {
            self.results_by_pid.get(&local_pid).map(String::as_str)
        } else {
            None
        };
        match mine {
            Some(m) if m != "PLAYING" && m != "INVALID" => {
                result = if m == "CONCEDED" { "LOST" } else { m }.to_owned();
            }
            // 本地玩家都没认出来时没有「对手」可言：取第一个玩家的结果取反等于随机猜边
            _ if local_pid == 0 => {}
            _ => {
                // 反推：用对手的结果取反（对手投降 / 离开 = 我方胜）
                for (pid, v) in &self.results_by_pid {
                    if *pid == local_pid {
                        continue;
                    }
                    if v == "WON" {
                        result = "LOST".to_owned();
                    } else if v == "LOST" || v == "CONCEDED" {
                        result = "WON".to_owned();
                    } else if v == "TIED" {
                        result = "TIED".to_owned();
                    }
                    if result != "UNKNOWN" {
                        break;
                    }
                }
            }
        }
        let mut opp_name: Option<String> = None;
        if self.is_bg() {
            // 战棋大厅 8 人都有名，「最后一个有名者」是无关玩家；只认当前交手对手，没有就不写
            let next_opp = self.bg_next_opp_pid();
            if next_opp != 0 {
                if let Some(opp) = self.players.get(&next_opp) {
                    if opp.player_id != local_pid {
                        opp_name = opp.name.clone();
                    }
                }
            }
        } else {
            let my_team = self.team_id_of(local_pid);
            let pids: Vec<i64> = self.players.values().map(|p| p.player_id).collect();
            for pid in pids {
                if pid == local_pid {
                    continue;
                }
                let Some(name) = self.players.get(&pid).and_then(|p| p.name.clone()) else {
                    continue;
                };
                // 同队（TEAM_ID 相同）的是队友，不是对手
                if my_team.is_some() && self.team_id_of(pid) == my_team {
                    continue;
                }
                opp_name = Some(name);
            }
        }
        // 战绩可信门槛：local 已解析且由玩家名解析（弱启发不算）、双名局校验无冲突、非观战、非重连合成局
        let local_resolved = self.local_player_id > 0
            && self.local_via_names
            && self.local_conflict_pid == 0
            && !self.spectating
            && !self.catchup_guard
            && !self.synthesized_start;
        if !local_resolved {
            self.note_unrecorded(log_time);
        }
        let spectated = if self.spectating || self.catchup_guard {
            Some(true)
        } else {
            None
        };
        self.emit(PowerEvent::GameOver {
            result,
            turns: self.last_turn,
            my_name,
            opp_name,
            local_resolved,
            log_time: log_time.filter(|s| !s.is_empty()).map(str::to_owned),
            spectated,
        });
    }

    /// 记一条「本局不记战绩」的原因（与上面 `local_resolved` 的各项一一对应，可同时成立，全列）。
    /// 附模式、回合、DebugPrintGame 真名数、是否经重连快照接续、终局时刻，供真机日志定位。
    fn note_unrecorded(&mut self, log_time: Option<&str>) {
        let mut why: Vec<&str> = Vec::new();
        if self.local_player_id <= 0 {
            why.push("未识别本地玩家");
        } else if !self.local_via_names {
            why.push("本地玩家仅由调度期揭示弱启发认定（未经玩家名确认）");
        }
        if self.local_conflict_pid != 0 {
            why.push("双名局交叉校验冲突");
        }
        if self.spectating {
            why.push("观战");
        }
        if self.catchup_guard {
            why.push("追赶观战守卫未撤");
        }
        if self.synthesized_start {
            why.push("重连快照合成局（未见 CREATE_GAME）");
        }
        if self.unrecorded_notes.len() >= UNRECORDED_NOTES_MAX {
            self.unrecorded_notes.remove(0);
        }
        self.unrecorded_notes.push(format!(
            "{}；模式={}，回合={}，真名数={}{}，终局时刻={}",
            why.join("、"),
            self.meta.game_type.as_deref().unwrap_or("?"),
            self.last_turn,
            self.printed_names,
            if self.resumed_from_snapshot {
                "，经重连快照接续"
            } else {
                ""
            },
            log_time.filter(|s| !s.is_empty()).unwrap_or("?"),
        ));
    }

    /// 取走「本局不记战绩」诊断（见 `unrecorded_notes`）。hm-core 不依赖日志框架，由宿主
    /// 在解析器锁外写日志；不取也只留最近 `UNRECORDED_NOTES_MAX` 条。
    pub fn take_unrecorded_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.unrecorded_notes)
    }

    /// 取走其他一次性诊断（见 `diag_notes`，如本地玩家更正）。宿主在解析器锁外写日志。
    pub fn take_diag_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.diag_notes)
    }

    /* -------------------------------------------------- 局内状态复位 */

    /// 顶层触发只发一次；公开身份迟到时等待，块尾仍未知则保留空身份计数。
    fn emit_secret_trigger(&mut self, ending: bool) {
        let Some(root_block_seq) = self.play_stack.first().map(|b| b.seq) else {
            return;
        };
        let Some(frame) = self.play_stack.last_mut() else {
            return;
        };
        let Some(card_id) = frame.secret_trigger.as_ref() else {
            return;
        };
        if card_id.is_empty() && !ending {
            return;
        }
        let event = PowerEvent::SecretTriggered {
            entity_id: frame.entity_id,
            card_id: frame.secret_trigger.take().unwrap_or_default(),
            controller: frame.actor_controller,
            block_seq: frame.seq,
            root_block_seq,
        };
        self.emit(event);
    }

    fn reset_game(&mut self) {
        self.action_checkpoint = None;
        self.entities.clear();
        self.origin_entity_high_water = 0;
        self.be_named_seen.clear();
        self.be_numeric_noted.clear();
        self.assemble_noted.clear();
        self.players.clear();
        self.hand_count.clear();
        self.deck_count.clear();
        self.game_entity_id = 0;
        self.pending_entity = None;
        self.zero_tag_definitions.clear();
        self.live_definitions = false;
        self.pending_play_zones.clear();
        self.two_mana_payment_order = 0;
        self.last_two_mana_payment.clear();
        self.suppressed_play_ctrl.clear();
        self.hero_wanted.clear();
        self.current_hero_by_pid.clear();
        self.hero_emitted.clear();
        self.local_player_id = 0;
        self.mulligan_phase = false;
        self.setup_phase = true;
        self.last_turn = 0;
        self.current_player_id = 0;
        // 没等到 BLOCK_END 的 PLAY 再也封不了口：结果按未知封口，tracker 不再等它
        for frame in self.play_stack.drain(..) {
            frame.play_target.abandon();
        }
        self.sub_spells.clear();
        self.results_by_pid.clear();
        self.meta = GameMetaState::default();
        self.game_over_emitted = false;
        self.local_via_names = false;
        self.local_emit_deferred = false;
        self.weak_local_src = None;
        self.local_conflict_pid = 0;
        self.printed_names = 0;
        self.name_lines_seen = 0;
        self.synthesized_start = false;
        self.resumed_from_snapshot = false;
        self.synthesized_snapshot_active = false;
        self.pending_create_game = None;
        self.pending_joust_infos = 0;
        self.pending_damage_meta = None;
        self.damage_meta_targets.clear();
        self.armor_damage = None;
        self.pending_discover = None;
        self.bg_next_opp_by_pid.clear();
        self.chosen_deck_top = false;
        self.bg_seat_alias_owner.clear();
        self.bg_seat_named_turn = 0;
        self.terminal_since.clear();
        self.last_counts = None;
        self.last_meta_key.clear();
        self.parse_error_count = 0;
        self.last_parse_error.clear();
        // spectating 有意保留：观战会话跨多局，由 ==== 标记行 / reset_spectating() 控制
        // out 也有意保留：它是本行事件出口，不是局内状态
    }
}

#[cfg(test)]
#[path = "power_tests.rs"]
mod tests;
