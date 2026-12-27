//! `impl RulesProvider for RuleSet`：把 [`crate::rules::RuleSet`] 接到
//! [`crate::tracker::rules_api::RulesProvider`] 上。
//!
//! tracker 只声明了 trait 形状并给出 `NoRules`
//! 空实现，规则层提供表与查询函数。本模块进行接口转发和类型适配；
//! 奥秘触发、上下文、墓地池种类和玩家标签直接共用规则层类型。
//! 主要适配包括下表，持有上限另将 `Option<i64>` 转为 `Option<usize>`：
//!
//! | 转换 | 原因 |
//! | --- | --- |
//! | `rules_api::CounterTable` → 规则 JSON 的表名 | 规则层按字符串键存各张白名单，trait 侧是枚举（见 [`CounterTable::as_key`](crate::tracker::rules_api::CounterTable::as_key)） |
//! | `CardData` → [`RelatedCardLite`] | `secret_ids_from_related_cards` 只用 `id` / `type` / `mechanics` 三项 |
//!
//! # 逐项对照
//!
//! | `RulesProvider` | `RuleSet` |
//! | --- | --- |
//! | `oracle_base_id` | [`oracles::oracle_base_id`](crate::rules::oracles::oracle_base_id)（自由函数，剥 `CORE_` / `VAN_`） |
//! | `oracle_of` | [`RuleSet::oracle_of`] |
//! | `held_oracle_cap` | [`RuleSet::held_oracle_cap`]（`Option<i64>` → `Option<usize>`，负数 / 溢出按「不封顶」） |
//! | `secrets_eliminated_by` | [`RuleSet::secrets_eliminated_by`]（trait 侧 ctx 必给，故恒 `Some`） |
//! | `normalize_secret_id` | [`RuleSet::normalize_secret_id`] |
//! | `secret_ids_from_related_cards` | [`SecretTables::secret_ids_from_related_cards`](crate::rules::secrets::SecretTables::secret_ids_from_related_cards) |
//! | `secret_source_eliminations` | [`RuleSet::secret_source_eliminations`] |
//! | `secret_trigger_info` | [`RuleSet::secret_trigger_info`] |
//! | `player_counter_tag` | `special_counters().player_counter_tags()[tag]` |
//! | `counter_table_contains` | `special_counters().table(name).contains(strip_set_prefix(id))` |
//! | `libram_reduction_on_play` / `_on_death` | [`LIBRAM_REDUCTION_ON_PLAY`] / [`LIBRAM_REDUCTION_ON_DEATH`] |
//! | `pool_kind_of` | [`RuleSet::pool_kind_of`] |
//! | `draw_pool_of` / `gen_pool_of` / `deck_affect_of` | [`RuleSet::draw_pool_of`] / [`RuleSet::gen_pool_of`] / [`RuleSet::deck_affect_of`]（直接借出规则层的过滤器，不复制） |
//! | `deck_list_of` / `deck_condition_of` / `hand_condition_of` | [`RuleSet::deck_list_of`] / [`RuleSet::deck_condition_of`] / [`RuleSet::hand_condition_of`]（同上） |
//! | `highlight_of` | [`RuleSet::highlight_of`]（协同高亮，`card-support-questions.md` Q28；同上直接借出） |
//! | `copies_from_opponent` | `deck_affect()` 的同名查询（`copiedFromOpponentCreators`） |
//! | `enchantment_grants_mechanic` | `deck_affect().grants_mechanic`（`grantedMechanics`） |
//! | `sideboard_kind` / `deck_taint_on_play` / `deck_consumed_at_start` | [`RuleSet::sideboard_kind`] / `deck_model()` 的同名查询 |
//! | `copies_deck_at_setup` / `unreliable_creator` | `deck_model()` 的 `copies_deck_at_setup` / `is_unreliable_creator` |
//! | `creator_display_parent` | `deck_model()` 的同名查询（`creatorDisplayParents`） |
//! | `passive_hero_power` | `deck_affect()` 的 `is_passive_hero_power` |
//! | `fizzle_source` | `oracles()` 的 `is_fizzle_source` |
//! | `is_faceless_enigma` / `past_secret_source` | `secrets()` 的同名查询 |
//!
//! 计数运算统一由 `RulesProvider` 的默认方法执行，规则层只提供表与每张牌的减费值。

use super::rules_api::{CounterTable, RulesProvider};
use crate::card_id::strip_set_prefix;
use crate::cards_db::CardData;
use hm_contract::types::OracleKind;

use crate::rules::deck_affect::DeckAffectRule;
use crate::rules::deck_model::SideboardKind;
use crate::rules::gen_pool::GenPoolFilter;
use crate::rules::highlights::HighlightRule;
use crate::rules::pools::{DeckListRule, DrawPoolFilter, HandCondition, PoolKind};
use crate::rules::secrets::{RelatedCardLite, SecretTrigger, SecretTriggerCtx, SecretTriggerInfo};
use crate::rules::special_counters::{
    PlayerCounterTagKind, LIBRAM_REDUCTION_ON_DEATH, LIBRAM_REDUCTION_ON_PLAY,
};
use crate::rules::RuleSet;

/// `CardData` → [`RelatedCardLite`]（只取判定用到的三项）。
fn related_lite(card: &CardData) -> RelatedCardLite {
    RelatedCardLite {
        id: card.id.clone(),
        card_type: card.card_type.clone(),
        mechanics: card.mechanics.clone().unwrap_or_default(),
    }
}

/// 先剥系列前缀，再查询圣契减费表中的值。
fn libram_per(table: &[(&str, i64)], card_id: &str) -> Option<i64> {
    let base = strip_set_prefix(card_id);
    table.iter().find(|(id, _)| *id == base).map(|(_, n)| *n)
}

impl RulesProvider for RuleSet {
    fn assemble(&self) -> Option<&crate::rules::assemble::AssembleTables> {
        Some(RuleSet::assemble(self))
    }

    fn start_deck(&self) -> Option<&crate::rules::start_deck::StartDeckTables> {
        Some(RuleSet::start_deck(self))
    }

    fn once_per_game_of(
        &self,
        card_id: &str,
    ) -> Option<crate::rules::once_per_game::OncePerGameRule> {
        RuleSet::once_per_game_of(self, card_id)
    }

    fn oracle_base_id(&self, card_id: &str) -> String {
        crate::rules::oracles::oracle_base_id(card_id).to_owned()
    }

    fn oracle_of(&self, card_id: &str) -> Option<OracleKind> {
        RuleSet::oracle_of(self, card_id)
    }

    fn held_oracle_cap(&self, card_id: &str) -> Option<usize> {
        // 未登记上限为 None；
        // 负数 / 溢出同样按「不封顶」处理，绝不把上限截成 0 导致整条记录被跳过。
        RuleSet::held_oracle_cap(self, card_id).and_then(|cap| usize::try_from(cap).ok())
    }

    fn secrets_eliminated_by(&self, trigger: SecretTrigger, ctx: &SecretTriggerCtx) -> Vec<String> {
        RuleSet::secrets_eliminated_by(self, trigger, Some(ctx))
    }

    fn normalize_secret_id(&self, card_id: &str) -> String {
        RuleSet::normalize_secret_id(self, card_id)
    }

    fn fixed_creator_secrets(&self, card_id: &str) -> Option<&[String]> {
        RuleSet::fixed_creator_secrets(self, card_id)
    }

    fn secret_ids_from_related_cards(&self, related: &[CardData]) -> Option<Vec<String>> {
        let lite: Vec<RelatedCardLite> = related.iter().map(related_lite).collect();
        self.secrets().secret_ids_from_related_cards(&lite)
    }

    fn secret_source_eliminations(
        &self,
        pool_ids: &[String],
        allowed: Option<&[String]>,
    ) -> Vec<String> {
        RuleSet::secret_source_eliminations(self, pool_ids, allowed)
    }

    fn secret_trigger_info(&self, normalized_card_id: &str) -> SecretTriggerInfo {
        RuleSet::secret_trigger_info(self, normalized_card_id)
    }

    fn secret_requires_played_minion_alive(&self, card_id: &str) -> bool {
        self.secrets().secret_requires_played_minion_alive(card_id)
    }

    fn player_counter_tag(&self, tag: &str) -> Option<PlayerCounterTagKind> {
        self.special_counters()
            .player_counter_tags()
            .get(tag)
            .copied()
    }

    fn counter_table_contains(&self, table: CounterTable, card_id: &str) -> bool {
        self.special_counters()
            .table(table.as_key())
            .contains(strip_set_prefix(card_id))
    }

    fn counter_table_ids(&self, table: CounterTable) -> Vec<&str> {
        self.special_counters()
            .table(table.as_key())
            .iter()
            .map(String::as_str)
            .collect()
    }

    fn counter_icon(&self, counter_key: &str) -> Option<&str> {
        self.special_counters().icon_of(counter_key)
    }

    fn counter_class_icon(&self, group: &str, klass: &str) -> Option<&str> {
        self.special_counters().class_icon_of(group, klass)
    }

    fn counter_class_icons(&self, group: &str) -> Vec<&str> {
        self.special_counters().class_icons_of(group)
    }

    fn libram_reduction_on_play(&self, card_id: &str) -> Option<i64> {
        libram_per(&LIBRAM_REDUCTION_ON_PLAY, card_id)
    }

    fn libram_reduction_on_death(&self, card_id: &str) -> Option<i64> {
        libram_per(&LIBRAM_REDUCTION_ON_DEATH, card_id)
    }

    fn pool_kind_of(&self, card_id: &str) -> Option<PoolKind> {
        RuleSet::pool_kind_of(self, card_id)
    }

    fn draw_pool_of(&self, card_id: &str) -> Option<&DrawPoolFilter> {
        RuleSet::draw_pool_of(self, card_id)
    }

    fn deck_list_of(&self, card_id: &str) -> Option<&DeckListRule> {
        RuleSet::deck_list_of(self, card_id)
    }

    fn deck_condition_of(&self, card_id: &str) -> Option<&DrawPoolFilter> {
        RuleSet::deck_condition_of(self, card_id)
    }

    fn hand_condition_of(&self, card_id: &str) -> Option<&HandCondition> {
        RuleSet::hand_condition_of(self, card_id)
    }

    fn gen_pool_of(&self, card_id: &str) -> Option<&GenPoolFilter> {
        RuleSet::gen_pool_of(self, card_id)
    }

    fn deck_affect_of(&self, card_id: &str) -> Option<&DeckAffectRule> {
        RuleSet::deck_affect_of(self, card_id)
    }

    fn highlight_of(&self, card_id: &str) -> Option<&HighlightRule> {
        RuleSet::highlight_of(self, card_id)
    }

    fn highlight_mechanic_set_contains(&self, mechanic: &str, card_id: &str) -> bool {
        self.highlight_mechanic_contains(mechanic, card_id)
    }

    fn highlight_filter_matches(
        &self,
        db: &dyn crate::cards_db::CardsDb,
        card: &CardData,
        filter: &GenPoolFilter,
    ) -> Option<bool> {
        RuleSet::highlight_filter_matches(self, db, card, filter)
    }

    fn is_enemy_target_spell(&self, card: &CardData) -> bool {
        RuleSet::is_enemy_target_spell(self, card)
    }

    fn is_opponent_creator_pool(&self, card_id: &str) -> bool {
        self.opponent_creator_pools().contains(card_id)
    }

    fn opponent_creator_pools(
        &self,
    ) -> Option<&crate::rules::opponent_creator_pools::OpponentCreatorPoolTables> {
        Some(RuleSet::opponent_creator_pools(self))
    }

    fn card_families(&self) -> Option<&crate::rules::card_families::CardFamilyTables> {
        Some(RuleSet::card_families(self))
    }

    fn player_effect_of(
        &self,
        card_id: &str,
    ) -> Option<&crate::rules::deck_affect::PlayerEffectRule> {
        self.deck_affect().player_effect_of(card_id)
    }

    fn played_global_effect_of(
        &self,
        card_id: &str,
    ) -> Option<&crate::rules::deck_affect::GlobalCardEffectRule> {
        self.deck_affect().played_global_effect_of(card_id)
    }

    fn copies_from_opponent(&self, creator_card_id: &str) -> bool {
        self.deck_affect().copies_from_opponent(creator_card_id)
    }

    fn enchantment_grants_mechanic(&self, enchantment_id: &str, mechanic: &str) -> bool {
        self.deck_affect().grants_mechanic(enchantment_id, mechanic)
    }

    fn arena_sideboard(&self, owner: &str) -> Option<&[String]> {
        self.deck_model().arena_sideboard(owner)
    }

    fn sideboard_kind(&self, owner_card_id: Option<&str>, owner_dbf: i64) -> Option<SideboardKind> {
        RuleSet::sideboard_kind(self, owner_card_id, owner_dbf)
    }

    fn deck_taint_on_play(&self, card_id: &str) -> bool {
        self.deck_model().taints_on_play(card_id)
    }

    fn deck_consumed_at_start(&self, card_id: &str) -> bool {
        self.deck_model().is_consumed_at_start(card_id)
    }

    fn copies_deck_at_setup(&self, creator_card_id: &str) -> bool {
        self.deck_model().copies_deck_at_setup(creator_card_id)
    }

    fn unreliable_creator(&self, card_id: &str) -> bool {
        self.deck_model().is_unreliable_creator(card_id)
    }

    fn creator_pool_excluded(&self, card_id: &str) -> bool {
        self.deck_model().creator_pool_excluded(card_id)
    }

    fn creator_display_parent(&self, card_id: &str) -> Option<&str> {
        self.deck_model().creator_display_parent(card_id)
    }

    fn hand_buff_target_type(&self, card_id: &str) -> Option<&str> {
        self.deck_model().hand_buff_target_type(card_id)
    }

    fn is_silent_deck_removal(&self, card_id: &str) -> bool {
        self.deck_model().is_silent_deck_removal(card_id)
    }

    fn player_effect_parent(&self, enchant_id: &str) -> Option<&str> {
        self.deck_affect()
            .player_effect_of(enchant_id)
            .map(|e| e.card_id.as_str())
    }

    fn passive_hero_power(&self, card_id: &str) -> bool {
        self.deck_affect().is_passive_hero_power(card_id)
    }

    fn fizzle_source(&self, card_id: &str) -> bool {
        self.oracles().is_fizzle_source(card_id)
    }

    fn is_faceless_enigma(&self, card_id: Option<&str>, dbf_id: Option<i64>) -> bool {
        self.secrets().is_faceless_enigma(card_id, dbf_id)
    }

    fn past_secret_source(&self, creator_card_id: &str) -> Option<&str> {
        self.secrets().past_secret_source(creator_card_id)
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::secrets::{SecretTrigger, SecretTriggerCtx};
    use crate::rules::special_counters::COUNTER_TABLE_NAMES;
    use crate::rules::RuleSet;
    use crate::tracker::rules_api::{CounterTable, RulesProvider, COUNTER_TABLES_ALL};
    use hm_contract::types::OracleKind;
    use std::path::PathBuf;

    fn repo_rules_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules")
    }

    /// 各张表的枚举名与 JSON 键同集同序：任一侧加表而另一侧忘了加，这里就红。
    #[test]
    fn counter_table_keys_match_rule_table_names() {
        let from_enum: Vec<&str> = COUNTER_TABLES_ALL.iter().map(|t| t.as_key()).collect();
        assert_eq!(from_enum, COUNTER_TABLE_NAMES.to_vec());
        // as_key 无重复（match 写错抄漏会撞名）
        let mut sorted = from_enum.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), from_enum.len(), "as_key 有重复");
    }

    /// 仓库内规则表下，每张表名都能在 JSON 里查到（不是全空降级）。
    #[test]
    fn every_counter_table_resolves_against_repo_rules() {
        let rules = RuleSet::load(&repo_rules_dir());
        assert!(rules.rule_data_issues().is_empty());
        for table in COUNTER_TABLES_ALL {
            assert!(
                !rules.special_counters().table(table.as_key()).is_empty(),
                "{} 在 specialCounters.json 里查不到",
                table.as_key()
            );
        }
    }

    /// 真表下的几条已知结论（与 `crates/hm-golden/tests/rules.rs` 同源，只验接线）。
    #[test]
    fn provider_reads_the_real_tables() {
        let rules = RuleSet::load(&repo_rules_dir());
        let p: &dyn RulesProvider = &rules;
        assert_eq!(p.oracle_base_id("CORE_ETC_113"), "ETC_113");
        assert!(
            p.counter_table_contains(CounterTable::LibramCards, "BT_025"),
            "圣契表应含 BT_025"
        );
        // 时光之穴重印沿用青玉机制；部分仅 referencedTags 提到 JADE_GOLEM，须由表识别。
        for id in [
            "WON_067", "WON_070", "WON_082", "WON_084", "WON_118", "WON_303",
        ] {
            assert!(
                p.ids_touch_counter(&[id], CounterTable::JadeCounterCards),
                "仅带 {id} 也应启用青玉协同计数器"
            );
        }
        assert!(!p.ids_touch_counter(&["HERO_03by"], CounterTable::JadeCounterCards));
        assert_eq!(p.libram_reduction_on_play("CORE_BT_026"), Some(2));
        assert_eq!(p.libram_reduction_on_death("GDB_726"), Some(1));
        assert!(p.player_counter_tag("CORPSES").is_some());
        assert!(p.player_counter_tag("NOT_A_TAG").is_none());
        assert!(
            !p.secret_trigger_info(&p.normalize_secret_id("CORE_EX1_294"))
                .manual_only,
            "镜像实体（EX1_294）在触发表内"
        );
        assert!(
            p.secret_trigger_info("CFM_026").manual_only,
            "CFM_026 仍使用手动排除"
        );
        assert!(
            !p.secrets_eliminated_by(SecretTrigger::MinionPlayed, &SecretTriggerCtx::default())
                .is_empty(),
            "打出随从应能排除若干奥秘"
        );
    }

    /// 整表读出的 id 与「含不含」同一份：每一张读出的 id 都在表里，空规则表读出空表。
    #[test]
    fn counter_table_ids_lists_the_whole_table() {
        let rules = RuleSet::load(&repo_rules_dir());
        let p: &dyn RulesProvider = &rules;
        let ids = p.counter_table_ids(CounterTable::SecretsTriggeredCounterCards);
        assert_eq!(ids, ["DMF_109", "MIS_914", "TTN_088"]);
        for table in COUNTER_TABLES_ALL {
            let ids = p.counter_table_ids(table);
            assert!(!ids.is_empty(), "{} 读出空表", table.as_key());
            for id in ids {
                assert!(
                    p.counter_table_contains(table, id),
                    "{} 读出的 {id} 表里却查不到",
                    table.as_key()
                );
            }
        }
        assert!(crate::tracker::rules_api::NoRules
            .counter_table_ids(CounterTable::SecretsTriggeredCounterCards)
            .is_empty());
    }

    /// 此前写死在 tracker 里的卡号现在都从仓库规则表读出来（接线 + 条目各一条）。
    #[test]
    fn provider_reads_the_formerly_hardcoded_ids_from_the_tables() {
        let rules = RuleSet::load(&repo_rules_dir());
        let p: &dyn RulesProvider = &rules;
        // 裂魂者阿扎莉娜的开局复制（`deckModel.json` `setupDeckCopyCreators`）
        assert!(p.copies_deck_at_setup("JAIL_430"));
        assert!(p.copies_deck_at_setup("CORE_JAIL_430"));
        assert!(
            !p.copies_deck_at_setup("TOY_700t5"),
            "套牌复制不走阿扎莉娜口径"
        );
        // 来源账本的不可信创建者（`deckModel.json` `unreliableCreators`）
        for id in [
            "CS2_053",
            "CORE_CS2_053",
            "BOT_914",
            "BOT_914h",
            "TOY_700",
            "VAC_444",
            "VAC_958",
        ] {
            assert!(p.unreliable_creator(id), "{id}");
        }
        assert!(!p.unreliable_creator("EX1_339"));
        // 找牌类（Firestone 19.3.2 `services/cards/card-tutors.ts`）：抽到的牌带它们的 CREATOR，但来自牌库
        for id in [
            "CATA_570e",
            "MEND_504",
            "EDR_234",
            "TLC_515",
            "TLC_515e",
            "TLC_603",
            "TIME_023",
            "TIME_031",
            "TIME_770",
        ] {
            assert!(p.unreliable_creator(id), "{id}");
        }
        assert!(
            !p.unreliable_creator("EDR_253"),
            "已撤回的新增项不进入来源排除表"
        );
        // 附魔 / 衍生 → 显示父卡（`deckModel.json` `creatorDisplayParents`）：只跳一层，父卡与未登记的回 `None`
        for (child, parent) in [
            ("CATA_570e", "CATA_570"),
            ("CATA_591e", "CATA_591"),
            ("TLC_515e", "TLC_515"),
            ("FIR_919e", "FIR_919"),
            ("END_025e", "END_025"),
            ("TIME_861e1", "TIME_861"),
            ("TIME_020t5t", "TIME_020"),
            ("TLC_817t3", "TLC_817"),
            ("TLC_817t4", "TLC_817"),
        ] {
            assert_eq!(p.creator_display_parent(child), Some(parent), "{child}");
            assert_eq!(p.creator_display_parent(parent), None, "{parent}");
        }
        assert_eq!(
            p.creator_display_parent("EDR_102t"),
            None,
            "黑暗之赐与狡诈拷问者只是前缀巧合，不是父卡"
        );
        // 拉吉的被动英雄技能（`deckAffect.json` `passiveHeroPowers`）
        assert!(p.passive_hero_power("BE_004p"));
        assert!(!p.passive_hero_power("BE_004"));
        // 摄影师菲兹尔拍快照（`oracles.json` `fizzleSources`）：快照 `ETC_113t` 是 fizzle 查询卡但不拍
        assert!(p.fizzle_source("CORE_ETC_113"));
        assert!(!p.fizzle_source("ETC_113t"));
        assert_eq!(p.oracle_of("ETC_113t"), Some(OracleKind::Fizzle));
        // 无面谜团（`secrets.json` `facelessEnigma`）：卡牌 id 或 dbfId
        assert!(p.is_faceless_enigma(Some("TIME_860"), None));
        assert!(p.is_faceless_enigma(None, Some(119_740)));
        assert!(!p.is_faceless_enigma(Some("EX1_287"), Some(1)));
        // 过去来源奥秘的附魔 → 来源卡（`secrets.json` `pastSecretEnchantments`），来源卡都有过去池
        for (ench, source) in [
            ("NX2_001e", "NX2_001"),
            ("WON_040e", "WON_040"),
            ("TIME_861e1", "TIME_861"),
        ] {
            assert_eq!(p.past_secret_source(ench), Some(source));
            assert_eq!(
                p.gen_pool_of(source).and_then(|f| f.source),
                Some(crate::rules::gen_pool::GenPoolSource::Past),
                "{source}"
            );
        }
        assert_eq!(p.past_secret_source("NX2_001"), None);
        // 两位古神的协同表与四古神表（`specialCounters.json`）
        assert!(p.counter_table_contains(CounterTable::DeathrattleSummonsCounterCards, "BE_017"));
        assert!(!p.counter_table_contains(CounterTable::DeathrattleSummonsCounterCards, "BE_784"));
        assert!(p.counter_table_contains(CounterTable::MinionManaCounterCards, "CORE_BE_784"));
        for id in ["BE_009", "BE_013", "BE_017", "BE_784"] {
            assert!(
                p.counter_table_contains(CounterTable::OldGodIds, id),
                "{id}"
            );
        }
        assert!(!p.counter_table_contains(CounterTable::OldGodIds, "BE_703"));
    }
}
