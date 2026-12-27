//! 标签：TAG_CHANGE 的应用（控制者 / 步骤 / 区域 / 计数）、补零标签、战斗与伤害、BE / 奥秘 / 计数器 / 构筑
//! 实体标签的转发、来源标签观察，以及标签名换算的自由函数。

use super::*;

/// 入口归一：这些数值写法（与构筑的 `CANT_PLAY`）在 [`PowerLogParser::apply_tag`] 入口改成规范名再存，
/// 之后的存取与转发只认名字。其余数值写法按原样存，由 [`wp1c_tag_name`] / [`be_tag_name`] 与
/// `tag_by_alias` 两种写法都认：日志对同一标签混用名字与数值时两种写法各存一份，并进入口会改变读到的值。
fn constructed_stored_tag_name(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "2" => "TAG_SCRIPT_DATA_NUM_1",
        "3" => "TAG_SCRIPT_DATA_NUM_2",
        "338" => "TAG_ONE_TURN_EFFECT",
        "CANT_PLAY" | "231" => "COUNTER",
        "398" => "NUM_FRIENDLY_MINIONS_THAT_DIED_THIS_TURN",
        "246" => "CANT_BE_TARGETED",
        "270" => "CANT_BE_TARGETED_BY_OPPONENTS",
        "311" => "CANT_BE_TARGETED_BY_SPELLS",
        "332" => "CANT_BE_TARGETED_BY_HERO_POWERS",
        "379" => "CANT_BE_TARGETED_BY_BATTLECRIES",
        "326" => "HEALING_DOES_DAMAGE",
        "291" | "CURRENT_SPELLPOWER" => "CURRENT_SPELLPOWER_BASE",
        "2258" | "CURRENT_TEMP_SPELLPOWER_BASE" => "CURRENT_TEMP_SPELLPOWER",
        "958" => "AMOUNT_HEALED_THIS_GAME",
        "386" => "POWERED_UP",
        "40" => "ATTACHED",
        "3630" => crate::card_id::TEMPORARY_TAG,
        "2363" => crate::events::RELIC_IMPROVEMENTS_TAG,
        // 构筑与竞技场的同一战斗状态可由数字或文本标签更新。
        "188" => "SILENCED",
        "189" => "WINDFURY",
        "190" => "TAUNT",
        "191" => "STEALTH",
        "194" => "DIVINE_SHIELD",
        "197" => "CHARGE",
        "217" => "DEATHRATTLE",
        "227" => "CANT_ATTACK",
        "297" => "NUM_ATTACKS_THIS_TURN",
        "413" => "CANNOT_ATTACK_HEROES",
        "444" => "EXTRA_ATTACKS_THIS_TURN",
        "240" => "IMMUNE",
        "260" => "FROZEN",
        "363" => "POISONOUS",
        "373" => "IMMUNE_WHILE_ATTACKING",
        "685" => "LIFESTEAL",
        "791" => "RUSH",
        "1085" => "REBORN",
        "1207" => "MEGA_WINDFURY",
        "1211" => "ELUSIVE",
        "1518" => "DORMANT",
        "2853" => "VENOMOUS",
        _ => return None,
    })
}

pub(super) fn stored_tag_name(tag: &str, bg: bool) -> &str {
    if !bg {
        if let Some(mapped) = constructed_stored_tag_name(tag) {
            return mapped;
        }
    }
    match tag {
        "202" => "CARDTYPE",
        "COUNTERED" | "340" => "COUNTER",
        "28" => "MAXHANDSIZE",
        "267" => "CARD_TARGET",
        "313" => "CREATOR",
        "385" => "DISPLAYED_CREATOR",
        "3433" => "CREATED_BY_MINIATURIZE",
        "3434" => "CREATED_BY_GIGANTIFY",
        "515" => "ADDITIONAL_PLAY_REQS_1",
        "262" => "LINKED_ENTITY",
        "1565" => "COPIED_FROM_ENTITY_ID",
        "2088" => "COIN_CARD",
        "2353" => "LOCATION_ACTION_COOLDOWN",
        "2837" => "CARD_ALTERNATE_COST",
        "1524" => "CORRUPT",
        "1551" => "CORRUPTED_CARD",
        "4572" => "CRAFTABLE_FIRST_HALF_DBID",
        "4573" => "CRAFTABLE_SECOND_HALF_DBID",
        "4957" => "ASSEMBLED_MINION",
        "471" => "MODULAR_ENTITY_PART_1",
        "472" => "MODULAR_ENTITY_PART_2",
        "418" => "NUM_RESOURCES_SPENT_THIS_GAME",
        "269" => "NUM_CARDS_PLAYED_THIS_TURN",
        "399" => "NUM_CARDS_DRAWN_THIS_TURN",
        "394" => "NUM_TIMES_HERO_POWER_USED_THIS_GAME",
        "245" => "CANT_BE_ATTACKED",
        "448" => "UNTOUCHABLE",
        "849" => "MAGNETIC",
        "2859" => "MAGNETIC_TO_RACE",
        "37" => "PROPOSED_DEFENDER",
        "36" => "DEFENDING",
        "271" => "NUM_TURNS_IN_PLAY",
        "4288" => "LEYLINE_EFFECT_INCREASE",
        "4283" => "LEYLINE_EXTRA_TRIGGER",
        "4629" => "EXTRA_ANIMAL_COMPANION",
        "3559" => "ASTEROID_EXTRA_DAMAGE",
        "4830" => "HIDDEN_SCRIPT_DATA_4",
        "4831" => "HIDDEN_SCRIPT_DATA_5",
        "4832" => "HIDDEN_SCRIPT_DATA_6",
        "4805" => "SILVER_HAND_RECRUIT_ATK_BUFF",
        "4806" => "SILVER_HAND_RECRUIT_HP_BUFF",
        "1336" => "HAS_BEEN_REBORN",
        "3567" => "IS_NIGHTMARE_BONUS",
        "3880" => "HAS_DARK_GIFT",
        "4865" => "DARK_GIFT_ENTITY",
        "2921" => "TAG_SCRIPT_DATA_NUM_6",
        "3563" => "LAUNCHPAD",
        "316" => "PARENT_CARD",
        "443" => "CHOOSE_ONE",
        "955" => "USE_ALTERNATE_CARD_TEXT",
        "1078" => "DISPLAY_CARD_ON_MOUSEOVER",
        "4" => "TAG_SCRIPT_DATA_ENT_1",
        "4240" => "SHATTERED",
        "3070" => "FORGE_REVEALED",
        "534" => "QUEST_PROGRESS",
        "4527" => "CTHUN_ABILITY1_USED",
        "4760" => "CTHUN_ABILITY2_USED",
        "4769" => "CTHUN_ABILITY3_USED",
        "4770" => "CTHUN_ABILITY4_USED",
        "535" => "QUEST_PROGRESS_TOTAL",
        "4914" => "BACON_OLD_GOD_ATTACK",
        "4915" => "BACON_OLD_GOD_HEALTH",
        "1556" => "SPAWN_TIME_COUNT",
        "3228" => "TOURIST",
        "2655" => "CARDTEXT_ENTITY_0",
        "2656" => "CARDTEXT_ENTITY_1",
        "18" => "LAST_AFFECTED_BY",
        "410" => "REVEALED",
        "2332" => "DREDGE",
        "2505" => "IMMOLATING",
        "2600" => "IMMOLATESTAGE",
        "4213" => "SUPPRESS_IMMOLATE_VISUAL_FOR_OPPONENT",
        name => name,
    }
}

/// 按实体转发的构筑标签的取值规则：
/// 整个值必须是整数（[`strict_int`]）；`HAS_BEEN_REBORN` / `IS_NIGHTMARE_BONUS` / `DISPLAY_CARD_ON_MOUSEOVER`
/// （关联牌 dbfId，0 = 没有）/ `TAG_SCRIPT_DATA_ENT_1`（实体 id）只发正值；`SHATTERED` 只发 1；
/// 其余 0 与负值照发。不发的返回 `None`。
pub(super) fn constructed_entity_tag_value(tag: &str, value: &str) -> Option<i64> {
    let value = strict_int(value)?;
    let accepted = match tag {
        "HAS_BEEN_REBORN"
        | "IS_NIGHTMARE_BONUS"
        | "DISPLAY_CARD_ON_MOUSEOVER"
        | "TAG_SCRIPT_DATA_ENT_1"
        | "CARDTEXT_ENTITY_0"
        | "CARDTEXT_ENTITY_1" => value > 0,
        "SHATTERED" => value == 1,
        "COIN_CARD" => matches!(value, 0 | 1),
        "DISPLAYED_CREATOR" => value >= 0,
        "SPAWN_TIME_COUNT" => value >= 2,
        _ => true,
    };
    accepted.then_some(value)
}

/// 奥秘职业 / 锁定、反制、预备、兆示等转发标签的规范名（名字或数值写法 → 名字）；不认领的返回 `None`。
///
/// `IMBUES_THIS_GAME` 的名字写法走原有分支，这里只认领它的数值写法 `3527`。
/// 构筑的 `CANT_PLAY`（231）与 `340` 已在入口规范成 `COUNTER`（[`stored_tag_name`]）；战棋不认领 `CANT_PLAY`。
pub(super) fn wp1c_tag_name(tag: &str) -> Option<&'static str> {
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

/// 37.0（黑暗帝国的统治）新标签与泰坦技能标签的规范名：名字或数值写法 → （名字，是否转发）；
/// 不认领的返回 `None`。不转发的几项只用于「按数字收到」诊断（见 [`PowerLogParser::note_be_tag_form`]）。
///
/// 泰坦技能 1–3 与古神技能 1–3 是同一组 GameTag（37.0 新名 `ACTIVATABLE_MINION_ABILITY_USED_n`），统一成泰坦旧名；
/// 第 4 项只有新名。拼装两半与成品的数值写法 `4572` / `4573` / `4957` 已在入口规范成名字（[`stored_tag_name`]）。
pub(super) fn be_tag_name(tag: &str) -> Option<(&'static str, bool)> {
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
        "ASSEMBLED_MINION" => ("ASSEMBLED_MINION", true),
        "ACTIVATABLE_MINION" | "4786" => ("ACTIVATABLE_MINION", false),
        "OLD_GOD" | "4754" => ("OLD_GOD", false),
        "OLD_GOD_TEXT" | "4528" => ("OLD_GOD_TEXT", false),
        "ASSEMBLE" | "CRAFT" | "4556" => ("ASSEMBLE", false),
        "CRAFTABLE_OUTPUT_POWER" | "4533" => ("CRAFTABLE_OUTPUT_POWER", false),
        _ => return None,
    })
}

/// 终态区：进入后实体不再回到对局（`SETASIDE` 不算，战棋阵容缓存会取回）。
pub(super) fn is_terminal_zone(zone: &str) -> bool {
    zone == "GRAVEYARD" || zone == "REMOVEDFROMGAME"
}

/// 构筑实体入场后（独立 ZONE 变化、推迟到块尾的打出、定义块入场或在场揭示）按卡牌类型补发的
/// 缓存数值标签，顺序即事件顺序：随从攻 / 血 / 伤害，武器另带耐久，地标带冷却。关键词不在这里——
/// 由 `emit_cached_keywords` 在数值标签之后单独补发；数值表不放关键词，避免两路混入，
/// `constructed_play_tags_hold_no_keywords` 用例把关。
pub(super) fn constructed_play_tags(card_type: Option<&str>) -> &'static [&'static str] {
    match card_type {
        Some("WEAPON") => &["ATK", "HEALTH", "DURABILITY", "DAMAGE"],
        Some("LOCATION") => &["HEALTH", "DAMAGE", "LOCATION_ACTION_COOLDOWN"],
        _ => &["ATK", "HEALTH", "DAMAGE"],
    }
}

pub(super) fn zero_fill_bit(tag: &str) -> ZeroFillBits {
    ZERO_FILL_TAGS
        .iter()
        .position(|t| *t == tag)
        .map_or(0, |i| 1 << i)
}

pub(super) fn zero_fill_tags(bits: ZeroFillBits) -> impl Iterator<Item = &'static str> {
    ZERO_FILL_TAGS
        .into_iter()
        .enumerate()
        .filter(move |(i, _)| bits & (1 << i) != 0)
        .map(|(_, tag)| tag)
}

impl PowerLogParser {
    /// 实体对 counts 的贡献（HAND/DECK 区、CARDTYPE 非 PLAYER/GAME/ENCHANTMENT、
    /// CONTROLLER>0），不可计数返回 `None`。判定口径与旧版 `emitCounts` 全表扫描一致。
    pub(super) fn count_slot(&self, id: i64) -> Option<(&'static str, i64)> {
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
    pub(super) fn set_tag_tracked(
        &mut self,
        id: i64,
        tag: &str,
        value: &str,
    ) -> (Option<String>, bool) {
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
    pub(super) fn write_tag(&mut self, id: i64, tag: &str, value: &str) -> Option<String> {
        if self.tag_of(id, tag) == Some(value) {
            return Some(value.to_owned());
        }
        let tags = &mut self.entity_mut(id)?.tags;
        match tags.get_mut(tag) {
            Some(slot) => Some(std::mem::replace(slot, value.to_owned())),
            None => tags.insert(tag.to_owned(), value.to_owned()),
        }
    }

    pub(super) fn bump_count(&mut self, zone: &str, controller: i64, delta: i64) {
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

    pub(super) fn emit_counts(&mut self) {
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
}

struct TagCtx<'a> {
    old: Option<&'a str>,
    silent_zone: bool,
    count_changed: bool,
    log_time: Option<&'a str>,
}

pub(super) enum TagSource<'a> {
    Log(Option<&'a str>),
    OmittedZero,
}

impl PowerLogParser {
    pub(super) fn apply_tag(
        &mut self,
        id: i64,
        tag: &str,
        value: &str,
        silent_zone: bool,
        source: TagSource<'_>,
    ) {
        let log_time = match source {
            TagSource::Log(time) => time,
            TagSource::OmittedZero => None,
        };
        let raw_tag = tag;
        let tag = stored_tag_name(tag, self.is_bg());
        let value = if tag == "CARDTYPE" {
            match value {
                "0" => "INVALID",
                "1" => "GAME",
                "2" => "PLAYER",
                "3" => "HERO",
                "4" => "MINION",
                "5" => "SPELL",
                "6" => "ENCHANTMENT",
                "7" => "WEAPON",
                "10" => "HERO_POWER",
                "39" => "LOCATION",
                _ => value,
            }
        } else {
            value
        };
        if let Some(definition) = self
            .pending_entity
            .as_mut()
            .filter(|d| d.id == id && d.zero_fill)
        {
            definition.zero_fill_seen |= zero_fill_bit(tag);
        }
        let (old, count_changed) = self.set_tag_tracked(id, tag, value);
        if matches!(tag, "TAG_SCRIPT_DATA_NUM_1" | "TAG_SCRIPT_DATA_NUM_2") {
            self.note_uluu_choice_tag(id, tag);
        }
        if tag == "COST" && !self.is_bg() {
            self.mark_omitted_cost(id, matches!(source, TagSource::OmittedZero));
            self.pending_cost_reads.insert(id);
            if strict_int(value).is_some_and(|value| value >= 0) {
                self.note_whispers_cost_read(id);
            }
        }
        if matches!(
            tag,
            "DAMAGE" | "LAST_AFFECTED_BY" | "TO_BE_DESTROYED" | "42"
        ) && !silent_zone
            && !self.is_entity_definition(id)
        {
            self.note_sabretooth_damage_tag(id, tag, value, old.as_deref());
        }
        self.apply_tag_pre_hooks(id, raw_tag, tag, value, old.as_deref(), silent_zone);
        if matches!(tag, "ZONE" | "ATTACHED" | "CREATOR" | "CONTROLLER")
            && old.as_deref() != Some(value)
            && !self.is_entity_definition(id)
        {
            self.observe_demonic_finale(id);
        }
        let targeting = crate::markers::TARGETING_RESTRICTIONS.contains(&tag);
        if self.is_bg() && (targeting || CONSTRUCTED_KEYWORD_TAGS.contains(&tag)) {
            return;
        }

        // 定义块内先缓存最终值，避免 GameTag 数值序导致身份未知时漏发；
        // 同时不在块内即时发出，防止收尾重放产生重复副作用。
        if targeting || DEFERRED_COMBAT_TAGS.contains(tag) {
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
                if value == "1" && old.as_deref() != Some("1") && !self.is_entity_definition(id) {
                    if let Some(ability) = crate::card_id::cthun_ability_index(name) {
                        let pid = self.player_id_of_entity(id);
                        let pid = if pid > 0 {
                            pid
                        } else {
                            self.tag_int(id, "CONTROLLER")
                        };
                        self.note_cthun_ability_tag(pid, ability);
                    }
                    self.note_primus_rune(id, name);
                }
                self.forward_be_tag(id, name, value);
                return;
            }
        }

        if tag == "REVEALED"
            && value == "1"
            && old.as_deref() != Some("1")
            && !self.is_entity_definition(id)
        {
            let ctrl = self.controller_of(id);
            self.note_cthun_domain_execution(id, ctrl);
        }
        // `BACON_SUBSET_*` 在真实日志（2019 / 2022 / 2024）里都挂在随从上，标记随从属于哪个子集，
        // GameEntity 上从来没有；本局可用种族只能读内存（HDT 同口径），日志侧不再转发。
        self.dispatch_tag(
            id,
            tag,
            value,
            TagCtx {
                old: old.as_deref(),
                silent_zone,
                count_changed,
                log_time,
            },
        );
    }

    fn mark_omitted_cost(&mut self, id: i64, omitted: bool) {
        if self
            .entities
            .get(&id)
            .is_some_and(|entity| entity.omitted_cost != omitted)
        {
            if let Some(entity) = self.entity_mut(id) {
                entity.omitted_cost = omitted;
            }
        }
    }

    fn note_primus_rune(&mut self, id: i64, tag: &str) {
        let rune = match tag {
            "TITAN_ABILITY_USED_1" => 1,
            "TITAN_ABILITY_USED_2" => 2,
            "TITAN_ABILITY_USED_3" => 4,
            _ => return,
        };
        if self.is_bg()
            || self.in_game_reset()
            || self.synthesized_snapshot_active
            || self.card_id_str(id) != crate::card_id::THE_PRIMUS
            || self.tag_of(id, "ZONE") != Some("PLAY")
        {
            return;
        }
        let controller = self.controller_of(id);
        if let Some(play) = self.play_stack.last_mut().filter(|play| {
            play.block_type == BlockType::Play
                && play.entity_id == id
                && !play.root_hand_play
                && controller > 0
                && play.actor_controller == controller
        }) {
            play.card_mut().primus_runes_used |= rune;
        }
    }

    fn apply_tag_pre_hooks(
        &mut self,
        id: i64,
        raw_tag: &str,
        tag: &str,
        value: &str,
        old: Option<&str>,
        silent_zone: bool,
    ) {
        // 后续普通冻结或重新返场不能沿用先前的法术条件。
        if self.card_id_str(id) == crate::card_id::COLOSSUS_OF_THE_COLD
            && ((tag == "ZONE" && old == Some("PLAY") && value != "PLAY")
                || matches!((tag, value), ("FROZEN", "0") | ("SILENCED", "1")))
        {
            if let Some(entity) = self.entity_mut(id) {
                entity.tags.shift_remove("TAG_SCRIPT_DATA_NUM_1");
            }
        }
        if matches!(raw_tag, "POWERED_UP" | "386")
            && !self.synthesized_snapshot_active
            && self.pending_entity.as_ref().is_some_and(|def| {
                def.id == id
                    && def.revealed
                    && !def.is_create
                    && !def.synthesized_snapshot
                    && !def.identity_changed
            })
            && crate::card_id::powered_discover_cost_delta(self.card_id_str(id)).is_some()
        {
            if let Some(play) = self
                .play_stack
                .last_mut()
                .filter(|f| f.block_type == BlockType::Play && f.entity_id == id)
            {
                play.card_mut().discover_discount_active = value == "1";
            }
        }
        // Some public logs show only the new shifting enchantment inside the hand
        // card's own trigger. A repeated definition or reconnect is not a new roll.
        if tag == "ATTACHED"
            && old != Some(value)
            && crate::card_id::hand_shift_enchantment(self.card_id_str(id)).is_some()
        {
            if let Some(hand) = strict_int(value).filter(|&hand| hand > 0) {
                let controller = self.controller_of(hand);
                let trigger = self
                    .play_stack
                    .last()
                    .filter(|frame| {
                        frame.block_type == BlockType::Trigger
                            && frame.entity_id == hand
                            && frame.actor_controller == controller
                    })
                    .map(|f| f.seq);
                if let Some(seq) =
                    trigger.filter(|_| self.opponent_hand_can_transform(hand, controller))
                {
                    let effect = crate::card_id::hand_shift_enchantment(self.card_id_str(id));
                    self.record_shifting_roll(hand, controller, hand, effect, seq);
                }
            }
        }
        if tag == "ARMOR" && !silent_zone {
            self.note_lavagorger_armor(id, old, value);
            if self
                .play_stack
                .last()
                .is_some_and(|f| f.card().ivory_discovery.is_some())
            {
                self.note_ivory_rook_armor(id, old, value);
            }
        }
        if matches!(tag, "ZONE" | "CONTROLLER")
            && old.is_some_and(|prior| prior != value)
            && self
                .entities
                .get(&id)
                .is_some_and(|e| e.trust_fall.is_some())
        {
            // A play reveal may provide its stats after the zone tag in the same definition.
            let pending_play = tag == "ZONE"
                && old == Some("HAND")
                && value == "PLAY"
                && self
                    .play_stack
                    .last()
                    .is_some_and(|f| f.entity_id == id && f.block_type == BlockType::Play);
            if !pending_play {
                self.detach_trust_fall(id);
            } else if !self.is_entity_definition(id) {
                self.observe_trust_fall_face(id, false);
            }
        }
        self.note_origin_tag(id, tag, value);
        if matches!(
            tag,
            "CONTROLLER"
                | "CREATOR"
                | "DISPLAYED_CREATOR"
                | "ZONE"
                | "CRAFTABLE_FIRST_HALF_DBID"
                | "CRAFTABLE_SECOND_HALF_DBID"
        ) && self
            .entities
            .get(&id)
            .is_some_and(|e| e.pending_assembly.is_some())
        {
            if matches!(tag, "CONTROLLER" | "CREATOR" | "DISPLAYED_CREATOR")
                && old.is_some_and(|prior| prior != "0" && prior != value)
            {
                self.clear_pending_assembly(id);
            } else if !self.is_entity_definition(id) {
                self.publish_pending_assembly(id);
            }
        }
    }

    pub(super) fn observe_demonic_finale(&mut self, enchant: i64) {
        if self.card_id_str(enchant) != "ETC_083e"
            || self.is_bg()
            || self.synthesized_snapshot_active
            || self.in_game_reset()
            || self.tag_of(enchant, "ZONE") != Some("PLAY")
        {
            return;
        }
        let source = self.tag_int(enchant, "CREATOR");
        let target = self.tag_int(enchant, "ATTACHED");
        let controller = self.controller_of(enchant);
        if self.card_id_str(source) == "ETC_083"
            && target > 0
            && controller > 0
            && self.controller_of(target) == controller
            && self.controller_of(source) == controller
        {
            self.emit(PowerEvent::DemonicDynamicsFinale {
                source,
                target,
                controller,
            });
        }
    }

    fn dispatch_tag(&mut self, id: i64, tag: &str, value: &str, ctx: TagCtx<'_>) {
        let TagCtx {
            old,
            silent_zone,
            count_changed,
            log_time,
        } = ctx;
        match tag {
            "ATTACHED"
                if value != "0"
                    && old != Some(value)
                    && !silent_zone
                    && !self.is_entity_definition(id) =>
            {
                self.emit_entity_tag(id, tag, value);
                if let Some(target) = strict_int(value) {
                    self.note_constable_attachment(id, target);
                }
            }
            "CARD_TARGET" => self.note_play_target(id, value),
            "TO_BE_DESTROYED"
                if value == "1"
                    && old != Some(value)
                    && !silent_zone
                    && !self.is_entity_definition(id) =>
            {
                self.note_destroy_mark(id);
            }
            _ if CONTROLLER_COUNTER_TAGS.contains(&tag) => {
                self.note_controller_counter(id, tag, value);
            }
            "NUM_RESOURCES_SPENT_THIS_GAME"
            | "NUM_CARDS_PLAYED_THIS_TURN"
            | "NUM_CARDS_DRAWN_THIS_TURN"
            | "NUM_FRIENDLY_MINIONS_THAT_DIED_THIS_TURN"
            | "NUM_TIMES_HERO_POWER_USED_THIS_GAME"
            | crate::events::RELIC_IMPROVEMENTS_TAG
            | "HEALING_DOES_DAMAGE"
            | "MULLIGAN_STATE"
            | "TEAM_ID"
            | "FATIGUE"
            | "CURRENT_SPELLPOWER_BASE"
            | "CURRENT_TEMP_SPELLPOWER"
            | "SPELLPOWER_DOUBLE"
            | "INVOKE_COUNTER"
            | "CTHUN_ATTACK_BUFF"
            | "CTHUN_HEALTH_BUFF"
            | "IMBUES_THIS_GAME"
            | "STARSHIP_LAUNCH_COST_DISCOUNT" => {
                self.apply_player_misc_tag(id, tag, value, old, silent_zone);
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
            "ZONE" => self.apply_zone_tag(id, value, silent_zone, old),
            "CREATOR" | "CREATOR_DBID" | "DISPLAYED_CREATOR" => {
                self.apply_creator_or_display_tag(id, tag, value, old, silent_zone);
            }
            "CONTROLLER" => {
                // 控制权变更（精神控制 / 偷手牌 / 换库等）。创建块（silentZone）与初始赋值不算
                if let Some(old) = old.filter(|old| !silent_zone && *old != value) {
                    self.apply_controller_change(id, int_or_zero(old), int_or_zero(value));
                }
            }
            "TURN" | "CURRENT_PLAYER" | "PROPOSED_DEFENDER" | "DEFENDING" | "STEP" | "STATE" => {
                self.apply_game_flow_tag(id, tag, value, old, silent_zone, log_time);
            }
            "HERO_ENTITY" => self.apply_hero_entity_tag(id, value),
            "PLAYER_ID" => self.apply_player_id_tag(id, tag, value),
            // 玩家实体计数器标签；青玉魔像随从若带 JADE_GOLEM，用 CONTROLLER 会盖掉玩家计数，
            // 因此这一组只认玩家实体。
            "CORPSES"
            | "CORPSES_SPENT_THIS_GAME"
            | "CURRENT_EXCAVATE_TIER"
            | "MAX_EXCAVATE_TIER"
            | "MAXRESOURCES"
            | "MAXHANDSIZE"
            | "OVERLOAD_OWED"
            | "OVERLOAD_LOCKED"
            | "OVERLOAD_THIS_GAME"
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
            | "AMOUNT_HEALED_THIS_GAME"
            | "SILVER_HAND_RECRUIT_ATK_BUFF"
            | "SILVER_HAND_RECRUIT_HP_BUFF" => {
                self.apply_player_counter_tag(id, tag, value, old, silent_zone);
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
            | "CARDTEXT_ENTITY_0"
            | "CARDTEXT_ENTITY_1"
            | "SHATTERED"
            | "MODULAR_ENTITY_PART_1"
            | "MODULAR_ENTITY_PART_2"
            | "CARD_ALTERNATE_COST"
            | "COIN_CARD"
            | "SPAWN_TIME_COUNT" => self.note_constructed_entity_tag(id, tag, value, old),
            _ => self.apply_entity_state_tag(id, tag, value, old),
        }
        if !self.is_entity_definition(id)
            && matches!(
                tag,
                "TAG_SCRIPT_DATA_NUM_1"
                    | "TAG_SCRIPT_DATA_NUM_2"
                    | "ZONE"
                    | "CREATOR"
                    | "CREATOR_DBID"
                    | "DISPLAYED_CREATOR"
                    | "ATTACHED"
                    | "CONTROLLER"
            )
            && (self.card_id_str(id) == crate::card_id::FOLLOW_PLAYER_ENCHANT
                || !self.pending_follow_markers.is_empty())
        {
            self.resolve_follow_markers(id);
        }
    }

    fn apply_player_misc_tag(
        &mut self,
        id: i64,
        tag: &str,
        value: &str,
        old: Option<&str>,
        silent_zone: bool,
    ) {
        match tag {
            crate::events::RELIC_IMPROVEMENTS_TAG if !self.is_bg() => {
                let player_id = self.player_id_of_entity(id);
                if let Some(count) = strict_int(value).filter(|count| player_id > 0 && *count >= 0)
                {
                    if !silent_zone
                        && !self.is_entity_definition(id)
                        && count > old.and_then(strict_int).unwrap_or(0)
                    {
                        self.mark_relic_progress(player_id, RelicProgress::ReportedTotal);
                    }
                    self.emit(PowerEvent::PlayerTag {
                        player_id,
                        tag: tag.to_owned(),
                        value: count,
                    });
                }
            }
            "NUM_RESOURCES_SPENT_THIS_GAME" => {
                if !silent_zone && !self.is_entity_definition(id) {
                    if let Some(amount) = strict_int(value).filter(|amount| *amount >= 0) {
                        self.note_play_payment(id, amount, old);
                    }
                }
            }
            "NUM_CARDS_PLAYED_THIS_TURN" => {
                if !silent_zone && !self.is_entity_definition(id) {
                    self.note_card_play_count(id, value, old);
                }
            }
            "NUM_CARDS_DRAWN_THIS_TURN" => {
                if !silent_zone && !self.is_entity_definition(id) {
                    self.note_second_card_drawn(id, value, old);
                }
            }
            "NUM_FRIENDLY_MINIONS_THAT_DIED_THIS_TURN" if !self.is_bg() => {
                let player_id = self.player_id_of_entity(id);
                if player_id > 0 {
                    if let Ok(count) = value.parse::<i64>() {
                        self.emit(PowerEvent::PlayerTag {
                            player_id,
                            tag: tag.to_owned(),
                            value: count,
                        });
                    }
                }
            }
            "NUM_TIMES_HERO_POWER_USED_THIS_GAME" => {
                let player_id = self.player_id_of_entity(id);
                if player_id > 0 {
                    self.emit(PowerEvent::PlayerTag {
                        player_id,
                        tag: tag.to_owned(),
                        value: int_or_zero(value),
                    });
                    if !silent_zone && !self.is_entity_definition(id) {
                        self.note_hero_power_use(player_id, value, old);
                    }
                }
            }
            "HEALING_DOES_DAMAGE" if !self.is_bg() => {
                let player_id = self.player_id_of_entity(id);
                if let Some(value) = strict_int(value).filter(|v| *v >= 0 && player_id > 0) {
                    self.emit(PowerEvent::PlayerTag {
                        player_id,
                        tag: tag.into(),
                        value,
                    });
                }
            }
            "MULLIGAN_STATE" if !self.is_bg() && old != Some(value) => {
                let player_id = self.player_id_of_entity(id);
                if player_id > 0 {
                    match value {
                        "DEALING" => {
                            self.mulligan_dealing.insert(player_id, true);
                        }
                        "DONE" => {
                            self.mulligan_dealing.insert(player_id, false);
                        }
                        _ => {}
                    }
                }
                let submitted = match value {
                    "INPUT" => Some(false),
                    "DEALING" | "WAITING" | "DONE" => Some(true),
                    _ => None,
                };
                if let Some(submitted) = submitted.filter(|_| player_id > 0) {
                    self.emit(PowerEvent::PlayerTag {
                        player_id,
                        tag: tag.to_owned(),
                        value: i64::from(submitted),
                    });
                }
            }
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
            // 合计法伤只认玩家实体：手里的法术牌也带这个标签，那是单张牌的数值。
            // SPELLPOWER_DOUBLE 生效时这里仍是未翻倍的合计。
            "CURRENT_SPELLPOWER_BASE" => {
                let pid = self.player_id_of_entity(id);
                if let Some(base) = strict_int(value).filter(|_| pid != 0) {
                    self.emit(PowerEvent::PlayerTag {
                        player_id: pid,
                        tag: "CURRENT_SPELLPOWER".to_owned(),
                        value: base,
                    });
                }
            }
            "CURRENT_TEMP_SPELLPOWER" => {
                let pid = self.player_id_of_entity(id);
                if let Some(temporary) = strict_int(value).filter(|_| pid != 0 && !self.is_bg()) {
                    self.emit(PowerEvent::PlayerTag {
                        player_id: pid,
                        tag: tag.to_owned(),
                        value: temporary,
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
            _ => {}
        }
    }

    fn apply_creator_or_display_tag(
        &mut self,
        id: i64,
        tag: &str,
        value: &str,
        old: Option<&str>,
        silent_zone: bool,
    ) {
        if tag == "DISPLAYED_CREATOR" {
            if let Some(source) = strict_int(value).filter(|_| {
                !silent_zone
                    && !self.is_entity_definition(id)
                    && self.tag_of(id, "ZONE") == Some("DECK")
            }) {
                self.note_deck_transform_target(id, source);
            }
            if let Some(frame) = self.play_stack.last_mut() {
                let frame_entity = frame.entity_id;
                if let Some(target) = frame
                    .card_opt_mut()
                    .and_then(|c| c.transmogrifier_target.as_mut())
                {
                    if target.entity == id {
                        target.displayed = strict_int(value) == Some(frame_entity);
                    }
                }
            }
            if old == Some(value) {
                return;
            }
            if !silent_zone && !self.is_entity_definition(id) {
                self.note_scion_pick(id, value);
                self.note_hand_spell_replacement(id, value);
            }
            self.note_constructed_entity_tag(id, tag, value, old);
            return;
        }
        // 创建者标签在实体入区之后才补到（如对手手牌的衍生牌）：
        // 入区事件自带创建者。场上奥秘再次揭示时仍要核对来源实体，
        // 因为两张同名的创建者在 Reveal 中只有同一个卡号。
        if !silent_zone && !self.is_entity_definition(id) && old != Some(value) {
            self.emit_creator_update(id, tag, value);
        } else if tag == "CREATOR"
            && old != Some(value)
            && self.tag_of(id, "ZONE") == Some("SECRET")
            && self.pending_entity.as_ref().is_some_and(|d| {
                d.id == id && !d.is_create && !d.synthesized_snapshot && !d.identity_changed
            })
        {
            self.note_constructed_entity_tag(id, tag, value, old);
        }
    }

    fn apply_game_flow_tag(
        &mut self,
        id: i64,
        tag: &str,
        value: &str,
        old: Option<&str>,
        silent_zone: bool,
        log_time: Option<&str>,
    ) {
        match tag {
            "TURN" => {
                if id == self.game_entity_id {
                    let previous_turn = self.last_turn;
                    self.last_turn = js_parse_int(value)
                        .filter(|v| *v != 0)
                        .unwrap_or(self.last_turn);
                    if self.last_turn != previous_turn {
                        self.pending_bribe_copies.clear();
                        self.completed_attack_copy = None;
                    }
                    self.emit_turn();
                }
            }
            "CURRENT_PLAYER" => {
                let pid = self.player_id_of_entity(id);
                if pid != 0 && value == "1" {
                    if self.current_player_id != pid {
                        self.completed_attack_copy = None;
                    }
                    self.current_player_id = pid;
                    self.emit_turn();
                }
            }
            "PROPOSED_DEFENDER" => {
                if id == self.game_entity_id && !silent_zone && !self.is_entity_definition(id) {
                    if let Some(target) = strict_int(value).filter(|target| *target > 0) {
                        self.update_attack_defender(target);
                    }
                }
            }
            "DEFENDING" if value == "1" && !silent_zone && !self.is_entity_definition(id) => {
                // The combat tag can confirm a different defender even when a
                // proposed-defender update is absent from the log.
                if self
                    .play_stack
                    .last()
                    .is_some_and(|frame| frame.block_type == BlockType::Attack)
                {
                    self.update_attack_defender(id);
                }
            }
            "STEP" => {
                if id == self.game_entity_id && old != Some(value) && !silent_zone {
                    self.completed_attack_copy = None;
                }
                if id == self.game_entity_id
                    && value == "MAIN_END"
                    && old != Some(value)
                    && !silent_zone
                    && !self.is_entity_definition(id)
                    && !self.setup_phase
                    && !self.is_bg()
                    && self.play_stack.is_empty()
                    && self.current_player_id > 0
                    && self.last_turn > 0
                    && self.observed_remaining_mana(self.current_player_id) == Some(0)
                {
                    self.emit(PowerEvent::TurnEndedWithoutMana {
                        player_id: self.current_player_id,
                        turn: self.last_turn,
                    });
                }
                self.apply_step_tag(id, value);
            }
            "STATE" if value == "COMPLETE" && id == self.game_entity_id => {
                self.completed_attack_copy = None;
                self.emit_game_over(log_time);
            }
            _ => {}
        }
    }

    fn apply_player_counter_tag(
        &mut self,
        id: i64,
        tag: &str,
        value: &str,
        old: Option<&str>,
        silent_zone: bool,
    ) {
        let pid = self.player_id_of_entity(id);
        if pid == 0 || (tag == "MAX_EXCAVATE_TIER" && self.is_bg()) {
            return;
        }
        if tag == "CURRENT_EXCAVATE_TIER" {
            if let Some(spell) = self.sub_spells.last_mut().filter(|s| {
                s.source_entity_id == id
                    && s.depth == self.play_stack.len()
                    && s.prefab == EXCAVATE_SPAWN_COMMON
            }) {
                spell.excavate_tier = strict_int(value).filter(|n| (0..=3).contains(n));
            }
        }
        if tag == "AMOUNT_HEALED_THIS_GAME"
            && !self.is_bg()
            && !silent_zone
            && !self.synthesized_snapshot_active
            && !self.is_entity_definition(id)
        {
            if let Some((prior, now)) = old
                .and_then(strict_int)
                .zip(strict_int(value))
                .filter(|(prior, now)| *prior >= 0 && now > prior)
            {
                self.emit(PowerEvent::PlayerTag {
                    player_id: pid,
                    tag: crate::events::HEALING_INCREASE_TAG.into(),
                    value: now - prior,
                });
            }
        }
        let observed_state = !self.is_bg()
            && matches!(
                tag,
                "MAX_EXCAVATE_TIER"
                    | "CURRENT_EXCAVATE_TIER"
                    | "CORPSES"
                    | "RESOURCES"
                    | "RESOURCES_USED"
                    | "TEMP_RESOURCES"
                    | "MAXHANDSIZE"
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

    fn apply_entity_state_tag(&mut self, id: i64, tag: &str, value: &str, old: Option<&str>) {
        match tag {
            // COPIED_FROM_ENTITY_ID / LINKED_ENTITY 是复制来源：牌库里的复制牌据此反查原牌身份。
            // TAG_SCRIPT_DATA_NUM_1 / 2 是附魔的一对数值（血宝石：攻记 NUM_1、血记 NUM_2）。
            "ZONE_POSITION"
            | "COPIED_FROM_ENTITY_ID"
            | "DURABILITY"
            | "FORGED"
            | "NUM_TURNS_IN_HAND"
            | "ATTACHED" => self.emit_entity_tag(id, tag, value),
            "LINKED_ENTITY" => {
                if !self.is_entity_definition(id) {
                    if let Some(proxy) = self
                        .play_stack
                        .last_mut()
                        .filter(|frame| frame.entity_id == id)
                        .and_then(PlayFrame::card_opt_mut)
                        .and_then(|c| c.dark_gift.as_mut())
                    {
                        proxy.linked_target = strict_int(value).filter(|entity| *entity > 0);
                    }
                    self.resolve_sphere_choice(id, false);
                }
                self.emit_entity_tag(id, tag, value);
            }
            "ADDITIONAL_PLAY_REQS_1"
                if !self.is_bg()
                    && !self.is_entity_definition(id)
                    && self.card_id_str(id) == crate::card_id::NAGALING =>
            {
                self.emit_named_entity_tag(id, tag, value);
            }
            "MAGNETIC" | "MODULAR"
                if !self.is_bg() && !self.is_entity_definition(id) && value == "1" =>
            {
                self.note_late_magnetic_attachment(id);
            }
            "IMMOLATING" | "IMMOLATESTAGE" | "SUPPRESS_IMMOLATE_VISUAL_FOR_OPPONENT"
                if !self.is_bg() && !self.is_entity_definition(id) =>
            {
                self.emit_entity_tag(id, tag, value);
            }
            "REVEALED"
                if !self.is_bg()
                    && !self.is_entity_definition(id)
                    && value == "0"
                    && self.tag_of(id, "ZONE") == Some("HAND") =>
            {
                let controller = self.tag_int(id, "CONTROLLER");
                if self.local_player_id > 0 && controller > 0 && controller != self.local_player_id
                {
                    if let Some(entity) = self.entity_mut(id) {
                        Self::scrub_concealed_opp_hand_tags(entity, false);
                    }
                }
                self.emit_entity_tag(id, tag, value);
            }
            "POWERED_UP" if !self.is_bg() && matches!(value, "0" | "1") => {
                if let Some(def) = self.pending_entity.as_mut().filter(|def| def.id == id) {
                    def.powered_up = Some(value == "1");
                } else if self.tracks_powered_up(id) {
                    self.emit_named_entity_tag(id, tag, value);
                }
            }
            crate::card_id::TEMPORARY_TAG
                if !self.is_bg()
                    && !self.is_entity_definition(id)
                    && self.tag_of(id, "ZONE") == Some("HAND")
                    && matches!(value, "0" | "1") =>
            {
                self.emit_named_entity_tag(id, tag, value);
            }
            "TAG_SCRIPT_DATA_NUM_1" => {
                self.capture_defined_lightbug_count(id, value);
                if self.card_id_str(id) == crate::card_id::DELICIOUS_CHEESE {
                    if let Some(play) = self
                        .play_stack
                        .iter_mut()
                        .rfind(|block| block.block_type == BlockType::Play)
                        .filter(|play| play.entity_id == id)
                    {
                        play.card_mut().cheese_play_cost = strict_int(value)
                            .filter(|cost| *cost > 0)
                            .map(|cost| cost.min(10));
                    }
                }
                self.emit_entity_tag(id, tag, value);
            }
            "LOCATION_ACTION_COOLDOWN" => {
                if !self.is_entity_definition(id) && strict_int(value).is_some_and(|n| n > 0) {
                    if let Some(frame) = self.play_stack.last_mut().filter(|frame| {
                        frame.entity_id == id && frame.obs.location_activation.is_some()
                    }) {
                        frame.location_cooldown = true;
                    }
                }
                self.emit_entity_tag(id, tag, value);
            }
            "TAG_SCRIPT_DATA_NUM_2" => {
                self.emit_entity_tag(id, tag, value);
                if old != Some(value) {
                    self.note_godfrey_queue_count(id);
                }
            }
            "FORGE_REVEALED"
                if value == "1"
                    && !self.is_bg()
                    && !self.is_entity_definition(id)
                    && self.tag_of(id, "ZONE") == Some("HAND") =>
            {
                self.emit_entity_tag(id, tag, value);
            }
            "COST" => {
                if self.is_entity_definition(id) {
                    return;
                }
                if self.tag_of(id, "ZONE") == Some("HAND")
                    || (!self.is_bg() && matches!(self.tag_of(id, "ZONE"), Some("PLAY" | "DECK")))
                {
                    self.emit_entity_tag(id, tag, value);
                } else {
                    self.pending_cost_reads.shift_remove(&id);
                }
            }
            "PREMIUM" => {
                if self.is_pending_concealed_opening_opp_hand(id) {
                    return;
                }
                let controller = self.tag_int(id, "CONTROLLER");
                // R17.14-06 / R17.20-03：与 `emit_named_entity_tag` 对齐，脱敏隐匿牌库/未揭示对手牌库/隐藏对手实体的卡面（战棋模式恒返回 false）。
                let hide_face = self.hide_entity_tag_face(id, controller);
                let in_explicit_def = self
                    .pending_entity
                    .as_ref()
                    .is_some_and(|d| d.id == id && (d.revealed || d.explicit_face));
                let hide =
                    hide_face || (!in_explicit_def && self.hide_unrevealed_deck_tag(id, controller));
                let card_id = if hide {
                    String::new()
                } else {
                    self.card_id_of(id)
                };
                // 战棋三连提示必须按实体品质排除金色随从，不能依赖并不通用的 `_G` cardId 约定。
                // 注意：这一支**不带** cardType / zone（金标口径的事件形状）。
                let ev = PowerEvent::EntityTag {
                    pending_one_mana_cancelled: false,
                    pending_two_mana_cancelled: false,
                    cached_cost: false,
                    whispers_cost_blocks: Vec::new(),
                    entity_id: id,
                    controller,
                    card_id,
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
                    && int_or_zero(value) > old.map_or(0, int_or_zero)
                {
                    self.live_definitions = false;
                    self.emit(PowerEvent::Rewind {
                        source: "USED_REWIND".to_owned(),
                    });
                }
            }
            "EXHAUSTED" => {
                // 战棋英雄技能「本回合已用」信号：仅 HERO_POWER 实体需要转发。
                if self.tag_of(id, "CARDTYPE") == Some("HERO_POWER") {
                    self.emit_entity_tag(id, tag, value);
                }
            }
            // 生命 DAMAGE 的增量不是「受到伤害」：护甲换血、设定生命值（阿莱克丝塔萨）也会推高它。
            // 受到伤害只认 `Meta=DAMAGE`（handle_meta_line）。
            "DAMAGE" => {
                if self.sphere_choice.is_some_and(|choice| choice.weapon == id)
                    && self
                        .play_stack
                        .iter()
                        .any(|f| f.block_type == BlockType::Trigger && f.entity_id == id)
                    && !self.is_entity_definition(id)
                    && strict_int(value).is_some_and(|damage| {
                        damage == old.and_then(strict_int).unwrap_or(0).saturating_add(1)
                    })
                {
                    self.resolve_sphere_choice(id, true);
                }
                self.emit_combat_tag(id, tag, value);
            }
            "HEALTH" | "ARMOR" | "ATK" | "TAUNT" | "DIVINE_SHIELD" | "POISONOUS" | "VENOMOUS"
            | "WINDFURY" | "MEGA_WINDFURY" | "CLEAVE" | "REBORN" | "DEATHRATTLE" | "STEALTH"
            | "FROZEN" | "DORMANT" | "LIFESTEAL" | "SILENCED" | "IMMUNE" | "CANT_ATTACK"
            | "RUSH" | "CHARGE" | "ELUSIVE" | "IMMUNE_WHILE_ATTACKING"
            | "NUM_ATTACKS_THIS_TURN" | "EXTRA_ATTACKS_THIS_TURN" | "CANNOT_ATTACK_HEROES" => {
                self.emit_combat_tag(id, tag, value);
            }
            _ => {
                if !self.is_bg()
                    && !self.is_entity_definition(id)
                    && matches!(self.tag_of(id, "ZONE"), Some("HAND" | "PLAY"))
                    && crate::markers::is_entity_keyword(tag)
                {
                    self.emit_entity_tag(id, tag, value);
                }
            }
        }
    }

    /// `applyTag` 的 `case 'CONTROLLER'`：已有控制者之后的换控。
    pub(super) fn apply_controller_change(&mut self, id: i64, from_c: i64, to_c: i64) {
        if from_c == 0 || to_c == 0 || from_c == to_c {
            return;
        }
        for frame in &mut self.play_stack {
            let frame_entity = frame.entity_id;
            if let Some(card) = frame.card_opt_mut() {
                if card
                    .transmogrifier_target
                    .as_ref()
                    .is_some_and(|target| target.entity == id || frame_entity == id)
                {
                    card.transmogrifier_target = None;
                }
            }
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
            let zone = self.tag_str(id, "ZONE");
            let card_id = self.public_control_change_card_id(id, to_c, false);
            // R17.16-01：牌库内匿名换控（如暗偷）同步置 `hidden_in_deck = true`，
            // 确保后续库内 `ZONE_POSITION` 在曾经揭示+HIDE_ENTITY 与从未揭示空卡面两个世界 100% 同形。
            if !self.is_bg() && zone == "DECK" && card_id.is_empty() {
                if let Some(ent) = self.entity_mut(id) {
                    ent.hidden_in_deck = true;
                }
            }
            let ev = PowerEvent::ControlChange {
                entity_id: id,
                card_id,
                from_controller: from_c,
                to_controller: to_c,
                zone,
            };
            self.emit(ev);
            self.emit_counts();
        }
    }

    /// `applyTag` 的 `case 'STEP'`：开局 / 调度阶段边界与额外回合。
    pub(super) fn apply_step_tag(&mut self, id: i64, value: &str) {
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
                self.mulligan_choice_by_player.clear();
                self.unnamed_mulligan_owners.clear();
                self.emit(PowerEvent::Mulligan { active: false });
            }
            if value == "MAIN_START" || value == "MAIN_READY" || value == "MAIN_ACTION" {
                self.mulligan_dealing.clear();
            }
        }
        if self.setup_phase && (value == "MAIN_READY" || value == "MAIN_ACTION") {
            self.setup_phase = false;
            self.flush_deferred_local();
        }
        if id == self.game_entity_id && !self.is_bg() {
            let has_secret = self
                .entities
                .values()
                .any(|e| e.tags.get("ZONE").map(String::as_str) == Some("SECRET"));
            if has_secret && matches!(value, "MAIN_NEXT" | "MAIN_READY" | "MAIN_START_TRIGGERS") {
                if !self.in_secret_turn_start_window {
                    self.in_secret_turn_start_window = true;
                    self.emit(PowerEvent::PlayerTag {
                        player_id: self.current_player_id,
                        tag: crate::events::MAIN_START_STEP_TAG.to_owned(),
                        value: 0,
                    });
                }
            } else if self.in_secret_turn_start_window
                && matches!(value, "MAIN_START" | "MAIN_ACTION")
            {
                self.in_secret_turn_start_window = false;
                self.emit(PowerEvent::PlayerTag {
                    player_id: self.current_player_id,
                    tag: crate::events::MAIN_START_STEP_TAG.to_owned(),
                    value: 1,
                });
            }
        }
        // 额外回合：TURN 递增后 CURRENT_PLAYER 不变。MAIN_START_TRIGGERS 在正常切回合时
        // 晚于 CURRENT_PLAYER 切换；tracker 对无翻边的 turn 事件不切思考墙钟，
        // 因此这里每回合多发一次是安全的。
        if id == self.game_entity_id && value == "MAIN_START_TRIGGERS" {
            self.emit_turn();
        }
    }

    /// 磁力随从融合附魔在 `PLAY` 块内晚于主体移区创建时，通知追踪器取消未结算的 `MinionPlayed` 奥秘排除。
    pub(super) fn note_late_magnetic_attachment(&mut self, id: i64) {
        if self.is_bg() || self.in_game_reset() {
            return;
        }
        if self.tag_of(id, "MAGNETIC") != Some("1") && self.tag_of(id, "MODULAR") != Some("1") {
            return;
        }
        let creator = self.tag_creator_int(id);
        if creator <= 0 || creator == id {
            return;
        }
        if let Some(play) = self
            .play_stack
            .iter()
            .rev()
            .find(|f| f.block_type == BlockType::Play && f.entity_id == creator)
        {
            let ctrl = play.actor_controller;
            self.emit(PowerEvent::EntityTag {
                pending_one_mana_cancelled: false,
                pending_two_mana_cancelled: false,
                cached_cost: false,
                whispers_cost_blocks: Vec::new(),
                entity_id: creator,
                controller: ctrl,
                card_id: String::new(),
                tag: crate::events::MAGNETIZED_PLAY_TAG.to_owned(),
                value: 1,
                card_type: self.tag_opt(creator, "CARDTYPE"),
                zone: self.tag_opt(creator, "ZONE"),
            });
        }
    }

    /// `applyTag` 的 `case 'ZONE'` 分支（单独抽出，正文过长）。
    pub(super) fn apply_zone_tag(
        &mut self,
        id: i64,
        value: &str,
        silent_zone: bool,
        old: Option<&str>,
    ) {
        if silent_zone || old == Some(value) {
            return;
        }
        if !self.is_bg()
            && value == "DECK"
            && matches!(old, Some("HAND" | "PLAY"))
            && !self.pending_cost_reads.contains(&id)
        {
            // 退回/洗回牌库会清除旧手牌/场面附魔费用；新定义中刚上报的待发布费用仍须跨越本次移区保留。
            if let Some(entity) = self.entity_mut(id) {
                entity.tags.shift_remove("COST");
            }
        }
        if value == "PLAY" && self.card_id_str(id) == "GBL_003e" {
            let target = self.tag_int(id, "ATTACHED");
            if let Some(frame) = self
                .play_stack
                .last_mut()
                .filter(|frame| frame.block_type == BlockType::Power)
            {
                let card = frame.card_mut();
                if !card.gbl_discount_candidates.contains(&id) {
                    card.gbl_discount_candidates.push(id);
                }
                if let Some(choice) = card.hand_choices.iter_mut().find(|c| {
                    crate::card_id::strip_set_prefix(&c.source_card) == "WW_404"
                        && c.entered_hand
                        && c.selected == Some(target)
                }) {
                    choice.discount_enchantment = Some(id);
                }
            }
        }
        if value == "HAND" && matches!(old, None | Some("SETASIDE" | "CREATED")) {
            self.note_trust_fall_hand(id);
        }
        if let Some(card) = self.play_stack.last_mut().and_then(PlayFrame::card_opt_mut) {
            if value == "HAND" && old == Some("SETASIDE") {
                if let Some(ivory) = card.ivory_discovery.as_mut() {
                    ivory.ambiguous |= ivory.hand.replace(id).is_some();
                }
            }
            if let Some(choice) = card
                .hand_choices
                .iter_mut()
                .rev()
                .find(|c| c.selected == Some(id))
            {
                choice.entered_hand = value == "HAND" && matches!(old, Some("SETASIDE" | "DECK"));
            }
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
        self.emit_zone_change(id, &from_zone, value, from_ctrl, ZoneEmitFlags::default());
        if value == "PLAY" {
            self.emit_cached_constructed_play_combat(id, &[]);
        }
        if value == "HAND" {
            self.emit_cached_hand_state(id, false);
        }
        if value == "DECK"
            && !self.is_bg()
            && !self
                .entities
                .get(&id)
                .is_some_and(|e| e.hidden_in_deck || e.concealed_face)
        {
            self.emit_cached_cost(id);
        }
    }

    /// 定义块与独立 ZONE 变更共用结算边界，后到的反制标签先于打出消费。
    /// `reveal`：定义块同时揭示了身份，Reveal 随这次 Zone 一起推迟。
    pub(super) fn defer_play_zone(&mut self, id: i64, from: &str, to: &str, reveal: bool) -> bool {
        let play_seq = self
            .play_stack
            .iter()
            .rfind(|b| b.block_type == BlockType::Play && b.entity_id == id)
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
            if from == "HAND" && !self.is_bg() {
                self.emit_entity_tag(id, crate::events::DEFERRED_HAND_EXIT_TAG, "1");
                self.emit_counts();
            }
            return true;
        }
        false
    }
}

impl PowerLogParser {
    /// Which entities a [`ZERO_FILL_TAGS`] entry covers: attack on minions and weapons,
    /// cost on cards paid from hand, armor on heroes, quest progress once its goal is
    /// set, mana state, spell damage and its doubling on players.
    pub(super) fn zero_fill_applies(&self, id: i64, tag: &str) -> bool {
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
    pub(super) fn fill_omitted_zero_tags(&mut self) {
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
            self.apply_tag(id, tag, "0", is_create, TagSource::OmittedZero);
        }
    }

    /// `GameType` arrived: the queued definitions get their zeros unless a tag was
    /// written since.
    pub(super) fn fill_queued_zero_tags(&mut self) {
        let queued = std::mem::take(&mut self.zero_tag_definitions);
        if self.is_bg() {
            return;
        }
        for (id, omitted) in queued {
            for tag in zero_fill_tags(omitted) {
                if self.tag_of(id, tag).is_none() {
                    self.apply_tag(id, tag, "0", false, TagSource::OmittedZero);
                }
            }
        }
    }

    /// 按实体最终身份 / 区域过滤并发出战斗标签。
    pub(super) fn emit_combat_tag(&mut self, id: i64, tag: &str, value: &str) {
        let card_type = self.tag_of(id, "CARDTYPE").unwrap_or("");
        let is_hero = card_type == "HERO";
        let is_minion = card_type == "MINION";
        let is_weapon = card_type == "WEAPON";
        let is_location = card_type == "LOCATION";
        let bg = self.is_bg();
        let zone = self.tag_of(id, "ZONE").unwrap_or("");
        // A public minion can already be on the tracker's board by card ID while its
        // CARDTYPE is still missing. Preserve the explicit sleep/wake transition.
        if !bg
            && tag == "DORMANT"
            && zone == "PLAY"
            && matches!(card_type, "" | "INVALID")
            && !self.card_id_str(id).is_empty()
            && matches!(value, "0" | "1")
        {
            self.emit_entity_tag(id, tag, value);
            return;
        }
        if !bg && zone == "HAND" && (tag == "ATK" || tag == "HEALTH") {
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
        } else if matches!(
            tag,
            "NUM_ATTACKS_THIS_TURN" | "EXTRA_ATTACKS_THIS_TURN" | "CANNOT_ATTACK_HEROES"
        ) {
            if bg || zone != "PLAY" {
                return;
            }
            let allowed = is_minion
                || (is_hero && self.is_constructed_current_hero(id))
                || (tag == "CANNOT_ATTACK_HEROES" && is_weapon);
            if !allowed {
                return;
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
    pub(super) fn emit_damage_taken(&mut self, id: i64, amount: i64, single: bool) {
        if amount <= 0 || self.is_bg() || self.in_game_reset() {
            return;
        }
        let card_type = self.tag_of(id, "CARDTYPE").map(str::to_owned);
        let is_hero = card_type.as_deref() == Some("HERO");
        if is_hero && !self.is_constructed_current_hero(id) {
            return;
        }
        let mut attacker: Option<i64> = None;
        if let Some(top) = self.play_stack.last() {
            if top.block_type == BlockType::Attack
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
        if let Some(attacker) = attacker.filter(|_| card_type.as_deref() == Some("MINION")) {
            self.note_sabretooth_combat_damage(attacker, id, amount);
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
        let secret_action = self.secret_action();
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
            secret_action,
        };
        match armor {
            Some(before) if before > 0 && single => self.armor_damage = Some((ev, before)),
            _ => self.emit(ev),
        }
    }

    /// 护甲为正的英雄受伤后，客户端紧接着 `Meta=DAMAGE` 写该英雄的 ARMOR 新值。下一条 Power 行
    /// 正是它、且降量不超过伤害量时才算这次的吸收量；否则吸收量不明。事件在这一行的其他事件之前
    /// 发出，顺序与不等配对时相同。
    pub(super) fn settle_armor_damage(&mut self, line: &str) {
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

    /// Keep provenance-only aliases separate from the existing serialized
    /// creator events. Alias changes and explicit zeroes replace the same fact.
    /// `initial_controller` is written only when the definition closes.
    pub(super) fn note_origin_tag(&mut self, id: i64, tag: &str, value: &str) {
        use crate::events::{EntityOriginObservation, OriginCreator};
        let note: fn(&mut EntityOriginObservation, Option<i64>) = match tag {
            "CREATOR" => |origin, value| {
                origin.creator = value.map(|entity_id| OriginCreator {
                    entity_id,
                    ..Default::default()
                });
            },
            "DISPLAYED_CREATOR" => |origin, value| {
                origin.displayed_creator = value.map(|entity_id| OriginCreator {
                    entity_id,
                    ..Default::default()
                });
            },
            "TRANSFORMED_FROM_CARD" | "435" => |origin, value| {
                origin.transformed_from_card = value;
                origin.identity_changed |= value.is_some_and(|v| v > 0);
            },
            "TIMES_BEEN_TRANSFORMED" | "2321" => |origin, value| {
                origin.transform_count = value.filter(|count| *count >= 0);
            },
            "SHIFTING" | "438" => |origin, value| {
                origin.shifting = match value {
                    Some(0) => Some(false),
                    Some(1) => Some(true),
                    _ => None,
                };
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

    pub(super) fn origin_observation(
        &self,
        id: i64,
    ) -> Option<crate::events::EntityOriginObservation> {
        let mut origin = self.entities.get(&id)?.origin.clone();
        origin.creator = origin.creator.map(|c| self.origin_creator(c.entity_id));
        origin.displayed_creator = origin
            .displayed_creator
            .map(|c| self.origin_creator(c.entity_id));
        Some(origin)
    }

    pub(super) fn origin_creator(&self, entity_id: i64) -> crate::events::OriginCreator {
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

    /// 奥秘入区后补发它的 `CLASS` 与（已带锁时的）`SECRET_LOCKED`。
    ///
    /// 两者都写在 FULL_ENTITY 定义块里、先于延迟到块尾的 Zone 事件就位；跟在 Zone 之后发，
    /// tracker 收到时奥秘已经在 `active_secrets` 里。
    pub(super) fn emit_secret_entry_tags(&mut self, id: i64) {
        self.emit_secret_class(id);
        if let Some(v) = self.tag_by_alias(id, &SECRET_LOCKED_ALIASES) {
            if v != "0" {
                let v = v.to_owned();
                self.emit_named_entity_tag(id, "SECRET_LOCKED", &v);
            }
        }
    }

    /// SECRET 区实体的职业（`EntityTag { tag: "CLASS", value: CardClass 数值码 }`）。
    pub(super) fn emit_secret_class(&mut self, id: i64) {
        let code = self
            .tag_by_alias(id, &CLASS_ALIASES)
            .and_then(crate::cards_db::card_class_code);
        if let Some(code) = code {
            self.emit_named_entity_tag(id, "CLASS", &code.to_string());
        }
    }

    pub(super) fn tracks_powered_up(&self, id: i64) -> bool {
        if self.is_bg() {
            return false;
        }
        let face = self.card_id_str(id);
        match self.tag_of(id, "ZONE") {
            Some("HAND") => {
                // 本地 `SHOW_ENTITY` 可能晚于手牌标记更新到达。
                crate::card_id::has_hand_power_flag(face)
                    || (face.is_empty()
                        && self.local_player_id > 0
                        && self.controller_of(id) == self.local_player_id)
            }
            Some("PLAY") => face == crate::card_id::ERUPTING_VOLCANO,
            _ => false,
        }
    }

    pub(super) fn is_pending_concealed_opening_opp_hand(&self, id: i64) -> bool {
        if self.is_bg() || self.local_player_id <= 0 || !self.is_entity_definition(id) {
            return false;
        }
        let controller = self.tag_int(id, "CONTROLLER");
        if controller <= 0
            || controller == self.local_player_id
            || self.tag_of(id, "ZONE") != Some("HAND")
            || self.tag_by_alias(id, &["REVEALED", "410"]) == Some("1")
        {
            return false;
        }
        self.play_stack.last().is_some_and(|f| {
            f.block_type == BlockType::Trigger
                && f.entity_id == id
                && (f.card().opening_trigger
                    || self.setup_phase
                    || self.tag_by_alias(id, &["START_OF_GAME_KEYWORD", "968"]) == Some("1"))
        })
    }

    pub(super) fn emit_named_entity_tag(&mut self, id: i64, name: &str, value: &str) {
        if self.is_pending_concealed_opening_opp_hand(id) {
            return;
        }
        let (pending_one_mana_cancelled, pending_two_mana_cancelled) =
            self.note_pending_mana_cancels(id, name, value);
        let controller = self.tag_int(id, "CONTROLLER");
        let hide_face = self.hide_entity_tag_face(id, controller);
        let in_explicit_def = self
            .pending_entity
            .as_ref()
            .is_some_and(|d| d.id == id && (d.revealed || d.explicit_face));
        let hide = hide_face || (!in_explicit_def && self.hide_unrevealed_deck_tag(id, controller));
        let (card_id, card_type) = if hide {
            (String::new(), None)
        } else {
            (self.card_id_of(id), self.tag_opt(id, "CARDTYPE"))
        };
        let ev = PowerEvent::EntityTag {
            pending_one_mana_cancelled,
            pending_two_mana_cancelled,
            cached_cost: false,
            whispers_cost_blocks: Vec::new(),
            entity_id: id,
            controller,
            card_id,
            tag: name.to_owned(),
            value: int_or_zero(value),
            card_type,
            zone: self.tag_opt(id, "ZONE"),
        };
        self.emit(ev);
    }

    /// 37.0 标签的转发（`name` 已是 [`be_tag_name`] 给的规范名）。
    ///
    /// | 标签 | 转发 | 用途 |
    /// | --- | --- | --- |
    /// | `TITAN_ABILITY_USED_1..3`（3140–3142，新名 `ACTIVATABLE_MINION_ABILITY_USED_1..3`）、`ACTIVATABLE_MINION_ABILITY_USED_4`（4790） | `EntityTag` | 泰坦 / 古神已用技能 |
    /// | `CTHUN_ABILITY1..4_USED`（4527 / 4760 / 4769 / 4770） | `PlayerTag`（玩家实体优先，CONTROLLER 兜底：也兼容挂在克苏恩实体上） | 克苏恩技能计数 |
    /// | `CRAFTABLE_FIRST_HALF_DBID` / `CRAFTABLE_SECOND_HALF_DBID` / `ASSEMBLE_TARGET` / `ASSEMBLED_MINION`（4572 / 4573 / 4694 / 4957） | `EntityTag` | 拼装随从显示名 |
    pub(super) fn forward_be_tag(&mut self, id: i64, name: &'static str, value: &str) {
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
    pub(super) fn note_be_tag_form(&mut self, id: i64, raw: &str, name: &'static str) {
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

    /// 拼装随从诊断：仅当本局收到未命名数值形态的拼装标签（如 4573 / 4957）时记一行
    /// （每局至多 [`ASSEMBLE_NOTES_MAX`] 个实体），避免常规 37.2 命名日志产生误报 WARN。
    pub(super) fn note_assembled(&mut self, id: i64) {
        if !self.be_numeric_noted.contains("CRAFTABLE_SECOND_HALF_DBID")
            && !self.be_numeric_noted.contains("ASSEMBLED_MINION")
        {
            return;
        }
        if self.assemble_noted.len() >= ASSEMBLE_NOTES_MAX || !self.assemble_noted.insert(id) {
            return;
        }
        let get = |aliases: &[&str]| self.tag_by_alias(id, aliases).unwrap_or("?").to_owned();
        let [first, second] = CRAFTABLE_HALF_TAGS.map(|half| get(&[half]));
        let target = get(&["ASSEMBLE_TARGET", "4694"]);
        let assembled = get(&["ASSEMBLED_MINION"]);
        let creator = get(&["CREATOR"]);
        let card_id = self.card_id_of(id);
        self.push_diag_note(format!(
            "拼装随从：实体 {id} 卡号 {card_id} 前半 dbf {first} 后半 dbf {second} 来源 {creator}（ASSEMBLE_TARGET={target}，ASSEMBLED_MINION={assembled}）"
        ));
    }

    /// 同一标签的名字 / 数值两种写法里，实体上实际存着的那个值。
    pub(super) fn tag_by_alias(&self, id: i64, aliases: &[&str]) -> Option<&str> {
        aliases.iter().find_map(|a| self.tag_of(id, a))
    }

    /// 实体是任务 / 支线任务 / 任务线（它们也住在 SECRET 区）。
    pub(super) fn is_quest_entity(&self, id: i64) -> bool {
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
    pub(super) fn forward_secret_and_counter_tag(
        &mut self,
        id: i64,
        tag: &str,
        value: &str,
    ) -> bool {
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
                } else if !in_def && !self.is_bg() {
                    let player = self.controller_of(id);
                    if player > 0 && self.current_hero_by_pid.get(&player) == Some(&id) {
                        let card = self.card_id_of(id);
                        if !card.is_empty() {
                            self.emit_hero(player, id, &card);
                        }
                    }
                }
            }
            "SECRET_LOCKED" | "COUNTER" => {
                if !in_def {
                    if name == "COUNTER" && strict_int(value).is_some_and(|n| n > 0) {
                        if let Some(frame) = self
                            .play_stack
                            .first_mut()
                            .filter(|frame| frame.root_hand_play && frame.entity_id == id)
                        {
                            frame.counted_play_countered = true;
                        }
                        if let Some(frame) = self
                            .play_stack
                            .last_mut()
                            .filter(|frame| frame.payment.is_some_and(|(_, payer, _)| payer == id))
                        {
                            frame.opening_mana = None;
                            if let Some(observation) = &frame.obs.mana_exhaustion {
                                observation.abandon();
                            }
                        }
                    }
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

    pub(super) fn note_controller_counter(&mut self, id: i64, tag: &str, value: &str) {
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
    pub(super) fn forward_asteroid_extra_damage(&mut self, id: i64, value: &str) {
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
    pub(super) fn forward_hidden_script_data(&mut self, id: i64, tag: &str, value: &str) {
        if strict_int(value).is_some() {
            self.emit_entity_tag(id, tag, value);
        }
    }

    /// Missing/invalid values cannot establish an unmodified baseline (e.g. a six-cost pool).
    pub(super) fn forward_controller_counter(&mut self, id: i64, tag: &str, value: i64) {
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
    fn note_constructed_entity_tag(&mut self, id: i64, tag: &str, value: &str, old: Option<&str>) {
        let definition = self.pending_entity.as_mut().filter(|d| d.id == id);
        // 树人变形时，CHANGE_ENTITY 明确把原法术的 DBF 置零。
        // 仅撤销既有的关联。普通零值和没有带此标签的变形沿用原规则。
        let cleared_link = tag == "DISPLAY_CARD_ON_MOUSEOVER"
            && value == "0"
            && old.and_then(strict_int).is_some_and(|n| n > 0)
            && definition.as_ref().is_some_and(|d| d.identity_changed);
        let Some(value) = constructed_entity_tag_value(tag, value).or(cleared_link.then_some(0))
        else {
            return;
        };
        if let Some(definition) = definition {
            definition.entity_tags.retain(|(t, _)| t != tag);
            definition.entity_tags.push((tag.to_owned(), value));
        } else {
            self.forward_constructed_entity_tag(id, tag, value);
        }
    }

    /// 战棋不发：战棋里复生很多，用到这几个标签的牌只出现在构筑。
    fn note_scion_pick(&mut self, id: i64, value: &str) {
        let Some(source) = strict_int(value).filter(|&source| source > 0 && source != id) else {
            return;
        };
        let owner = self.controller_of(id);
        if owner <= 0
            || self.controller_of(source) != owner
            || !matches!(self.tag_of(id, "ZONE"), Some("HAND" | "SETASIDE"))
            || self.card_id_of(source) != crate::card_id::SCION_OF_INSIGHT
        {
            return;
        }
        if let Some(block) = self
            .play_stack
            .iter_mut()
            .rfind(|block| matches!(block.block_type, BlockType::Power | BlockType::Trigger))
            .filter(|block| block.entity_id == source)
        {
            block.card_mut().scion_pick = Some(id);
        }
    }

    pub(super) fn forward_constructed_entity_tag(&mut self, id: i64, tag: &str, value: i64) {
        if self.is_bg() {
            return;
        }
        if tag == "CREATOR" {
            if value > 0 && self.tag_of(id, "ZONE") == Some("SECRET") {
                self.emit_creator_update(id, tag, &value.to_string());
            }
            return;
        }
        if tag == "DISPLAYED_CREATOR" {
            let zone = self.tag_of(id, "ZONE");
            // Keep the public link up to date while a generated secret is in play.
            let generated_deck = zone == Some("DECK")
                && (((crate::card_id::is_deck_generation_source(self.card_id_str(value))
                    || crate::card_id::creates_on_own_deck_top(self.card_id_str(value)))
                    && self.controller_of(id) > 0
                    && self.controller_of(id) == self.controller_of(value))
                    || crate::card_id::strip_set_prefix(self.card_id_str(value))
                        == crate::card_id::MERCH_SELLER
                    || self.play_stack.last().is_some_and(|block| {
                        block.block_type == BlockType::Trigger
                            && crate::card_id::strip_set_prefix(self.card_id_str(block.entity_id))
                                == crate::card_id::MERCH_SELLER
                    })
                    || self
                        .play_stack
                        .iter()
                        .rfind(|block| {
                            matches!(block.block_type, BlockType::Power | BlockType::Trigger)
                        })
                        .is_some_and(|block| {
                            block.block_type == BlockType::Power
                                && (crate::card_id::creates_on_own_deck_top(
                                    self.card_id_str(block.entity_id),
                                ) || crate::card_id::strip_set_prefix(
                                    self.card_id_str(block.entity_id),
                                ) == crate::card_id::SHATTERED_REFLECTIONS)
                        }));
            if !matches!(zone, Some("HAND" | "SETASIDE" | "SECRET")) && !generated_deck {
                return;
            }
        }
        let in_active_play = self
            .play_stack
            .iter()
            .any(|f| f.block_type == BlockType::Play && f.entity_id == id);
        if tag == "CARD_ALTERNATE_COST"
            && self.tag_of(id, "ZONE") != Some("HAND")
            && !in_active_play
        {
            return;
        }
        if tag == "SPAWN_TIME_COUNT"
            && (self.tag_of(id, "CARDTYPE") != Some("ENCHANTMENT")
                || self.tag_of(id, "ZONE") != Some("PLAY"))
        {
            return;
        }
        self.emit_entity_tag(id, tag, &value.to_string());
    }

    pub(super) fn note_deck_transform_target(&mut self, id: i64, source: i64) {
        if source <= 0 || source == id {
            return;
        }
        let controller = self.controller_of(id);
        let Some(power) = self.direct_effect_frames().last().filter(|power| {
            controller > 0 && power.entity_id == source && power.actor_controller == controller
        }) else {
            return;
        };
        let Some(reveals) = power.card().deck_transform_reveals.as_ref() else {
            return;
        };
        let face_revealed = reveals.contains(&id);
        let source_card_id = self.card_id_str(source);
        let rafaam =
            crate::card_id::strip_set_prefix(source_card_id) == crate::card_id::ARCH_VILLAIN_RAFAAM;
        if rafaam
            && power
                .card()
                .rafaam_replacements
                .as_ref()
                .is_none_or(|slots| !slots.contains(&(id, false)))
        {
            return;
        }
        let Some(play_seq) = self.direct_deck_effect_play(source, source_card_id) else {
            return;
        };
        let source_card_id = source_card_id.to_owned();
        if !face_revealed {
            if let Some(entity) = self.entity_mut(id) {
                entity.card_id.clear();
                entity.concealed_face = true;
                for tag in ["CARDTYPE", "RARITY", "COST", "ATK", "HEALTH", "COIN_CARD"] {
                    entity.tags.shift_remove(tag);
                }
                if rafaam {
                    if entity
                        .origin
                        .creator
                        .as_ref()
                        .map(|creator| creator.entity_id)
                        != Some(source)
                    {
                        entity.origin.creator = None;
                        for tag in ["CREATOR", "CREATOR_DBID", CREATOR_CARDID_TAG] {
                            entity.tags.shift_remove(tag);
                        }
                    }
                    if entity
                        .origin
                        .displayed_creator
                        .as_ref()
                        .map(|creator| creator.entity_id)
                        != Some(source)
                    {
                        entity.origin.displayed_creator = None;
                        entity.tags.shift_remove("DISPLAYED_CREATOR");
                    }
                }
            }
        }
        self.emit(PowerEvent::DeckTransformTarget {
            entity_id: id,
            controller,
            source,
            source_card_id,
            play_seq,
            face_revealed,
        });
    }

    fn note_hand_spell_replacement(&mut self, id: i64, value: &str) {
        if self.is_bg() || self.tag_of(id, "ZONE") != Some("HAND") {
            return;
        }
        let Some(source) = strict_int(value).filter(|&source| source > 0 && source != id) else {
            return;
        };
        let controller = self.controller_of(id);
        let Some(block) = self
            .play_stack
            .last()
            .filter(|block| block.actor_controller == controller && block.entity_id == source)
        else {
            return;
        };
        if controller <= 0 || self.in_game_reset() {
            return;
        }
        use crate::card_id::{strip_set_prefix, AGENT_OF_THE_OLD_ONES, YOGG_ASCENT};
        let (effect, source_entity_id) =
            if block.card().yogg_ascent && self.card_id_str(id).is_empty() {
                (YOGG_ASCENT, Some(source))
            } else if block.block_type == BlockType::Power
                && block.target_entity_id == Some(id)
                && strip_set_prefix(self.card_id_str(source)) == AGENT_OF_THE_OLD_ONES
            {
                (AGENT_OF_THE_OLD_ONES, Some(source))
            } else {
                return;
            };
        self.emit(PowerEvent::HandSpellReplaced {
            entity_id: id,
            controller,
            effect_card_id: effect.into(),
            source_entity_id,
        });
    }
}
