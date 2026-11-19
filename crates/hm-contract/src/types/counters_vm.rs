//! 计数器视图模型：法术学派计数与 `AppState.counters` 的全部计数器字段。

use super::*;

contract! {
    /// 法术学派计数（`CountersVM.mySpellSchools` 的内联对象）。
    pub struct SpellSchoolCountVM {
        pub school: String,
        pub count: i64,
    }
}

contract! {
    /// 机制计数器面板：双方离散计数与协同标志。
    ///
    /// 全部数值字段都是**离散计数**，按口径用 `i64`；`*Synergy` 是可缺省布尔值。
    pub struct CountersVM {
        pub my_fatigue: i64,
        pub opp_fatigue: i64,
        pub my_minions_died: i64,
        pub opp_minions_died: i64,
        pub my_spell_schools: Vec<SpellSchoolCountVM>,
        pub opp_spell_schools: Vec<SpellSchoolCountVM>,
        pub my_cards_drawn: i64,
        pub opp_cards_drawn: i64,
        /// 双方场上随从总攻击力（不含英雄）
        pub my_board_atk: i64,
        pub opp_board_atk: i64,
        /// 我方本回合已打出的牌数（PLAY 块内；抄袭/捕鼠同源）
        pub my_cards_played_this_turn: i64,
        pub opp_cards_played_this_turn: i64,
        pub my_corpses: i64,
        pub opp_corpses: i64,
        pub my_corpses_spent: i64,
        pub opp_corpses_spent: i64,
        pub my_excavate: i64,
        pub opp_excavate: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_excavate_max: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_excavate_max: Option<i64>,
        pub my_dragons_played: i64,
        pub opp_dragons_played: i64,
        pub my_max_resources: i64,
        pub opp_max_resources: i64,
        /// 下回合过载（OVERLOAD_OWED）
        pub my_overload_owed: i64,
        pub opp_overload_owed: i64,
        /// 本回合锁定法力（OVERLOAD_LOCKED）
        pub my_overload_locked: i64,
        pub opp_overload_locked: i64,
        pub my_spells_this_turn: i64,
        pub opp_spells_this_turn: i64,
        pub my_spells_last_turn: i64,
        pub opp_spells_last_turn: i64,
        pub my_elementals_this_turn: i64,
        pub opp_elementals_this_turn: i64,
        pub my_elementals_last_turn: i64,
        pub opp_elementals_last_turn: i64,
        /// 本局已用英雄技能次数（NUM_TIMES_HERO_POWER_USED_THIS_GAME）
        pub my_hero_power: i64,
        pub opp_hero_power: i64,
        /// 本局已打出随从的不重复种族（万灵节）
        pub my_tribes: Vec<String>,
        pub opp_tribes: Vec<String>,
        /// 本职业非中立牌打出次数（Lightray 等）
        pub my_class_played: i64,
        pub opp_class_played: i64,
        /// 克苏恩攻/血加成（CTHUN_*_BUFF，展示时 +6）
        pub my_cthun_atk: i64,
        pub my_cthun_hp: i64,
        pub opp_cthun_atk: i64,
        pub opp_cthun_hp: i64,
        /// 已召唤青玉次数（JADE_GOLEM；下一次体积 = n+1）
        pub my_jade: i64,
        pub opp_jade: i64,
        /// 迦拉克隆祈求次数（INVOKE_COUNTER）
        pub my_galakrond: i64,
        pub opp_galakrond: i64,
        /// 破碎的克苏恩已集齐件数 0–4
        pub my_cthun_pieces: i64,
        pub opp_cthun_pieces: i64,
        pub my_pogo: i64,
        pub opp_pogo: i64,
        pub my_watch_post: i64,
        pub opp_watch_post: i64,
        pub my_libram: i64,
        pub opp_libram: i64,
        pub my_relic: i64,
        pub opp_relic: i64,
        /// 该侧手牌里深渊诅咒伤害合计（回合开始结算）。
        /// 手牌有诅咒但缺 TAG_SCRIPT_DATA_NUM_1 时缺省（整侧隐藏，不默认 1）。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_abyssal_curse: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_abyssal_curse: Option<i64>,
        pub my_imbue: i64,
        pub opp_imbue: i64,
        /// 星舰发射减费（STARSHIP_LAUNCH_COST_DISCOUNT）
        pub my_starship: i64,
        pub opp_starship: i64,
        /// 本局已打出奥秘（SECRET mechanic）
        pub my_secrets: i64,
        pub opp_secrets: i64,
        /// 明确触发次数；与施放次数独立，同名重复触发累计。无缺口时没触发写 0；历史有缺口（重连 / 中途接入 /
        /// 施放结果丢失）时缺省——断线期间触发的奥秘没有记录，整局次数无从得知。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_secrets_triggered: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_secrets_triggered: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_secrets_triggered_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_secrets_triggered_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_secrets_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_secrets_synergy: Option<bool>,
        /// 本局已打出神圣法术
        pub my_holy: i64,
        pub opp_holy: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_holy_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_holy_synergy: Option<bool>,
        /// 场上星舰零件（STARSHIP mechanic 随从）
        pub my_starship_pieces: i64,
        pub opp_starship_pieces: i64,
        // ---- 2026-09 扩充计数器（对标 Firestone；合成夹具验证，待真机复验）----
        /// 本局法术总数
        pub my_spells_played: i64,
        pub opp_spells_played: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_spells_played_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_spells_played_synergy: Option<bool>,
        /// 本局连击牌（打出过补充事实未知、卡面又没有连击的牌时缺省：它可能另带连击）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_combo: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_combo: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_combo_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_combo_synergy: Option<bool>,
        /// 本局他职业牌
        pub my_other_class: i64,
        pub opp_other_class: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_other_class_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_other_class_synergy: Option<bool>,
        /// 本局洗入牌库次数
        pub my_shuffled: i64,
        pub opp_shuffled: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_shuffled_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_shuffled_synergy: Option<bool>,
        /// 本局英雄攻击次数
        pub my_hero_attacks: i64,
        pub opp_hero_attacks: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero_attacks_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero_attacks_synergy: Option<bool>,
        /// 元素连续回合（含本回合）
        pub my_elemental_streak: i64,
        pub opp_elemental_streak: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_elemental_streak_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_elemental_streak_synergy: Option<bool>,
        /// 本局地标使用次数
        pub my_locations_used: i64,
        pub opp_locations_used: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_locations_used_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_locations_used_synergy: Option<bool>,
        /// 己方回合内英雄受伤合计
        pub my_damage_on_turn: i64,
        pub opp_damage_on_turn: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_damage_on_turn_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_damage_on_turn_synergy: Option<bool>,
        /// 本局龙进场数
        pub my_dragons_summoned: i64,
        pub opp_dragons_summoned: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_dragons_summoned_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_dragons_summoned_synergy: Option<bool>,
        /// 本局海盗进场数
        pub my_pirates_summoned: i64,
        pub opp_pirates_summoned: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_pirates_summoned_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_pirates_summoned_synergy: Option<bool>,
        /// 本局树人进场数
        pub my_treants: i64,
        pub opp_treants: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_treants_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_treants_synergy: Option<bool>,
        /// 本局树人阵亡数
        pub my_treants_dead: i64,
        pub opp_treants_dead: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_treants_dead_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_treants_dead_synergy: Option<bool>,
        /// 本局土灵魔像进场数
        pub my_earthen_golems: i64,
        pub opp_earthen_golems: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_earthen_golems_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_earthen_golems_synergy: Option<bool>,
        /// 本局不稳定的骷髅阵亡数
        pub my_volatile_skeletons: i64,
        pub opp_volatile_skeletons: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_volatile_skeletons_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_volatile_skeletons_synergy: Option<bool>,
        /// 本局艾尔文野猪阵亡数
        pub my_elwynn_boars: i64,
        pub opp_elwynn_boars: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_elwynn_boars_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_elwynn_boars_synergy: Option<bool>,
        /// 本局混乱触须打出数
        pub my_chaotic_tendrils: i64,
        pub opp_chaotic_tendrils: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_chaotic_tendrils_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_chaotic_tendrils_synergy: Option<bool>,
        /// 本局打出的非起始卡组牌
        pub my_not_in_deck: i64,
        pub opp_not_in_deck: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_not_in_deck_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_not_in_deck_synergy: Option<bool>,
        /// 本局过载总量（OVERLOAD_THIS_GAME）
        pub my_overload_game: i64,
        pub opp_overload_game: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_overload_game_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_overload_game_synergy: Option<bool>,
        /// 本局法术花费法力
        pub my_spell_mana: i64,
        pub opp_spell_mana: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_spell_mana_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_spell_mana_synergy: Option<bool>,
        /// 圣契减费合计
        pub my_libram_reduction: i64,
        pub opp_libram_reduction: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_libram_reduction_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_libram_reduction_synergy: Option<bool>,
        /// 我方发现次数（对手侧日志不可见）
        pub my_discovers: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_discovers_synergy: Option<bool>,
        /// 我方手牌中的龙（对手手牌身份多未知，不提供）
        pub my_dragons_in_hand: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_dragons_in_hand_synergy: Option<bool>,
        /// 无界空宇：双方抽/用/毁事件总数（单例，两侧同值）
        pub ceaseless: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub ceaseless_synergy: Option<bool>,
        pub my_minions_died_this_turn: i64,
        pub opp_minions_died_this_turn: i64,
        pub my_cards_drawn_this_turn: i64,
        pub opp_cards_drawn_this_turn: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_overload_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_overload_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_elementals_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_elementals_synergy: Option<bool>,
        /// 卡组含已核实龙协同卡（Kazakusan / Zarimi）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_dragons_synergy: Option<bool>,
        /// 对手已打出或已导入卡组含龙协同卡，不按职业猜测
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_dragons_synergy: Option<bool>,
        /// 卡组含已核实挖掘协同卡
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_excavate_synergy: Option<bool>,
        /// 对手已打出或已导入卡组含挖掘协同卡
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_excavate_synergy: Option<bool>,
        /// 卡组含已核实非 DK 尸体协同卡（Bygone Echoes）；DK 仍按职业 Auto
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_corpses_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_corpses_synergy: Option<bool>,
        /// 卡组含已核实学派协同卡（本局已施放学系）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_schools_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_schools_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_cthun_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_cthun_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_jade_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_jade_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_galakrond_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_galakrond_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_cthun_shattered_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_cthun_shattered_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_pogo_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_pogo_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_watch_post_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_watch_post_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_libram_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_libram_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_relic_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_relic_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_abyssal_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_abyssal_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_imbue_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_imbue_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_starship_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_starship_synergy: Option<bool>,
        // ---- 机制计数器 ----
        // 口径：缺省即 0 / 空 / false——只有非零 / 非空 / 为真才写出。渲染层按缺省读
        // （`num` / `flag` 早就把 undefined 当 0 / false），这样老金标的 391 份 `counters`
        // 不因加字段整体漂移。
        /// 兆示层数（`HERALD_COLOSSAL_AMOUNT`，0 值不覆盖）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_herald: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_herald: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_herald_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_herald_synergy: Option<bool>,
        /// 上一回合打出的种族（Kindred）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_kindred_races: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_kindred_races: Option<Vec<String>>,
        /// 上一回合施放的法术学派（Kindred）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_kindred_schools: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_kindred_schools: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_kindred_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_kindred_synergy: Option<bool>,
        /// 时空大盗拉法姆：已打出的不同拉法姆张数（满 9 张即斩杀）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_rafaam: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_rafaam: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_rafaam_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_rafaam_synergy: Option<bool>,
        /// 克苏恩技能已触发几种（`CTHUN_ABILITY1..4_USED`，0–4；缺省即 0）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_cthun_abilities: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_cthun_abilities: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_cthun_abilities_synergy: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_cthun_abilities_synergy: Option<bool>,
        /// 本局召唤的亡语随从数（恩佐斯减费进度；缺省 0）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_deathrattle_summons: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_deathrattle_summons: Option<i64>,
        /// 本局实际支付给随从的法力（亚煞极需 30；缺省 0）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_minion_mana: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_minion_mana: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_deathrattle_summons_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_deathrattle_summons_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_minion_mana_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_minion_mana_synergy: Option<bool>,
        /// 全场随从阵亡计数的协同位（只在为真时写出；数值复用双方阵亡数，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_died_all_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_died_all_synergy: Option<bool>,
        /// 本局用过的鲜血符文数（戈霍恩的提高进度；没用过时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_blood_runes: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_blood_runes: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_blood_runes_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_blood_runes_synergy: Option<bool>,
        /// 本局成功施放的虚空灵魂数（徽章显示下一只恶魔的费用 = 数 + 1；没施放过时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_void_soul: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_void_soul: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_void_soul_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_void_soul_synergy: Option<bool>,
        /// 本局阵亡的被绑的大法师数（没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_archmage: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_archmage: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_archmage_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_archmage_synergy: Option<bool>,
        /// 本局伊森德雷的死亡次数（徽章显示下次亡语召唤的龙数 = 次数 + 1；没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_ysondre: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_ysondre: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_ysondre_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_ysondre_synergy: Option<bool>,
        /// 本局成功施放的、卡面法力值消耗不低于 5 的法术数（奥兰纳召唤的龙数；没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_big_spells: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_big_spells: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_big_spells_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_big_spells_synergy: Option<bool>,
        /// 本局成功施放的星灵法术数（巨像的提升进度；没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_colossus: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_colossus: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_colossus_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_colossus_synergy: Option<bool>,
        /// 死亡之翼减费：本侧奥卓克希昂附魔 `CATA_497e` 记的减费之和（没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_deathwing: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_deathwing: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_deathwing_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_deathwing_synergy: Option<bool>,
        /// 本局友方角色（英雄与随从）的攻击次数（穆拉丁的奋战；没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_friendly_attacks: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_friendly_attacks: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_friendly_attacks_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_friendly_attacks_synergy: Option<bool>,
        /// 本局进场的野兽数，含召唤（荒野骑士 / 霜刃豹头领；没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_beasts_summoned: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_beasts_summoned: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_beasts_summoned_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_beasts_summoned_synergy: Option<bool>,
        /// 潜入葛拉卡的奖励：此后召唤的鱼人获得的攻击力与生命值（没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_golakka: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_golakka: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_golakka_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_golakka_synergy: Option<bool>,
        /// 基尔加丹的传送门：恶魔已累计获得的攻击力与生命值（没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_kiljaeden: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_kiljaeden: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_kiljaeden_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_kiljaeden_synergy: Option<bool>,
        /// 本局成功对角色施放的法术数（海上船歌；没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_target_spells: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_target_spells: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_target_spells_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_target_spells_synergy: Option<bool>,
        /// 本局恢复的生命值，取玩家实体的 `AMOUNT_HEALED_THIS_GAME`（晶角雄鹿；没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_healed: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_healed: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_healed_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_healed_synergy: Option<bool>,
        /// 本局召唤过的星界自动机数，按附魔 `TTN_401e` 进场计（下一个获得 +n/+n；没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_automaton: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_automaton: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_automaton_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_automaton_synergy: Option<bool>,
        /// 青玉展品本局获得的增益，按附魔 `TOY_803e` 进场计（+n/+n；没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_jade_display: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_jade_display: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_jade_display_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_jade_display_synergy: Option<bool>,
        /// 白银之手新兵本局获得的攻击力 / 生命值，按 `MEND_803e` / `MEND_800e` / `MEND_801e` 进场计（没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_recruit_buff_atk: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_recruit_buff_atk: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_recruit_buff_hp: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_recruit_buff_hp: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_recruit_buff_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_recruit_buff_synergy: Option<bool>,
        /// 星灵随从累计减费，按附魔 `SC_755e` 进场计，阿塔尼斯给的记 2（没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_protoss: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_protoss: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_protoss_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_protoss_synergy: Option<bool>,
        /// 阿沙隆的完美异变 `TLC_229t14e` 记下的进化，本地化卡名（没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_ashalon: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_ashalon: Option<Vec<String>>,
        /// 魔网：减费（解封魔网附魔 `MEND_501t2e` 张数）、效果加成（`LEYLINE_EFFECT_INCREASE`）、
        /// 额外触发（`LEYLINE_EXTRA_TRIGGER`），没有时缺省（Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_leyline_cost: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_leyline_cost: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_leyline_effect: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_leyline_effect: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_leyline_trigger: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_leyline_trigger: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_leyline_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_leyline_synergy: Option<bool>,
        /// 小行星的额外伤害，取 `ASTEROID_EXTRA_DAMAGE`（没有时缺省，Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_asteroid: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_asteroid: Option<i64>,
        /// 英雄技能次数计数的协同：本侧卡组 / 手牌 / 已打出里有明根捕食花或冰霜巨人（`HERO_POWER_COUNTER_CARDS`），
        /// 有时 0 次也自动显示；没有时缺省。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_hero_power_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_hero_power_synergy: Option<bool>,
        /// 友方随从阵亡计数的协同：本侧有星涌术、艾森娜或乌祖尔巨人（`DIED_COUNTER_CARDS`），
        /// 有时 0 个也自动显示；没有时缺省。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_died_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_died_synergy: Option<bool>,
        /// 本回合打出的连击牌数（卡库 `COMBO`，含被反制的；亚基巨怪 `BE_721` 每张减 (2)；回合边界清零）。
        /// 看全了就写实数（含确定的 0）；重连所在回合没看全、或本回合打出过说不准是不是连击的牌时缺省（不知道）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_combo_this_turn: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_combo_this_turn: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_combo_this_turn_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_combo_this_turn_synergy: Option<bool>,
        /// 本回合敌方英雄受到伤害的次数（每条 `Meta=DAMAGE` 受击算一次，含被护甲吸收的；狡诈的郊狼 `TIME_047`
        /// 每次减 (1)；对手侧是我方英雄受击次数；回合边界清零）。看全了就写实数（含确定的 0）；重连所在回合
        /// 没看全时缺省（不知道）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_enemy_hero_hits_this_turn: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_enemy_hero_hits_this_turn: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_enemy_hero_hits_this_turn_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_enemy_hero_hits_this_turn_synergy: Option<bool>,
        /// 本局弃掉的牌数：墓地里「弃牌」条目之和，按实体不去重（没有时缺省）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_discarded: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_discarded: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_discarded_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_discarded_synergy: Option<bool>,
        /// 本局施放的邪能法术数：学派施放计数里 `FEL` 的那一项，被反制的不算（没有时缺省）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_fel_spells: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_fel_spells: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_fel_spells_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_fel_spells_synergy: Option<bool>,
        /// 本局打出雷弗拉尔 `EDR_526` 的次数，复制与回手再打都算（没有时缺省）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_renferal: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_renferal: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_renferal_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_renferal_synergy: Option<bool>,
        /// 本局塔雅·陆行 `MEND_304` 的战吼次数 = 每张召唤动物伙伴的牌会**多**召唤的个数（徽章写 1 + n；
        /// 没有时缺省，`card-support-questions.md` Q17 中的持续效果约束）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_animal_companion: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_animal_companion: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_animal_companion_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_animal_companion_synergy: Option<bool>,
        /// 本局以恰好 2 费打出的牌数：打出者自己 PLAY 块里实付 `NUM_RESOURCES_SPENT_THIS_GAME` 增量恰为 2 的打出，
        /// 任何牌型都算、被反制的也算（法力已付），英雄技能不算（没有时缺省；HDT `CardsPlayedFor2ManaCounter`，
        /// `card-support-questions.md` Q17）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_two_mana: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_two_mana: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub my_two_mana_synergy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_two_mana_synergy: Option<bool>,
    }
}
