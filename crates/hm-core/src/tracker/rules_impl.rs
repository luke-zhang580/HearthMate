//! `impl RulesProvider for RuleSet`：把 [`crate::rules::RuleSet`] 接到
//! [`crate::tracker::rules_api::RulesProvider`] 上（三条接线之一）。
//!
//! tracker 只声明了 trait 形状（15 项）并给出 `NoRules`
//! 空实现，规则层只提供表与查询函数。本模块是两边的唯一焊点，**不含任何新逻辑**
//! —— 每一项都是「trait 方法 → `RuleSet` 同名函数」的直通，外加三类机械转换：
//!
//! | 转换 | 原因 |
//! | --- | --- |
//! | `rules_api::{SecretTrigger, SecretTriggerCtx, SecretTriggerInfo, PoolKind, PlayerCounterTagKind}` ↔ `rules::{secrets, pools, special_counters}` 的同名类型 | 两包并行时各自声明了一份；字段 / 变体逐一相同，转换是恒等映射（由本模块的用例逐变体锁住） |
//! | `rules_api::CounterTable` → 规则 JSON 的表名 | 规则层按字符串键存 44 张白名单，trait 侧是枚举（见 [`CounterTable::as_key`](crate::tracker::rules_api::CounterTable::as_key)） |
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
//! | `copies_from_opponent` | `deck_affect()` 的同名查询（`copiedFromOpponentCreators`，IR-A2-06-r1 / r2） |
//! | `enchantment_grants_mechanic` | `deck_affect().grants_mechanic`（`grantedMechanics`，H-119） |
//! | `sideboard_kind` / `deck_taint_on_play` / `deck_consumed_at_start` | [`RuleSet::sideboard_kind`] / `deck_model()` 的同名查询 |
//! | `copies_deck_at_setup` / `unreliable_creator` | `deck_model()` 的 `copies_deck_at_setup` / `is_unreliable_creator`（TD-E-109） |
//! | `creator_display_parent` | `deck_model()` 的同名查询（`creatorDisplayParents`） |
//! | `passive_hero_power` | `deck_affect()` 的 `is_passive_hero_power`（TD-E-109） |
//! | `fizzle_source` | `oracles()` 的 `is_fizzle_source`（TD-E-109） |
//! | `is_faceless_enigma` / `past_secret_source` | `secrets()` 的同名查询（TD-E-109） |
//!
//! 计数运算统一由 `RulesProvider` 的默认方法执行，规则层只提供表与每张牌的减费值。
//!
//! # `SecretTriggerCtx` 的形状对齐
//!
//! 两边都是 14 个全 `Option` 字段，语义同为「缺字段 = 无法确认 ⇒ 不排除」，
//! 字段名逐一相同。`secret_ctx` 是逐字段搬运，`ctx_shapes_match` 用例用
//! 「每个字段单独置位」的 14 次往返锁住它不漏字段。

use super::rules_api::{
    CounterTable, PlayerCounterTagKind as ApiTagKind, PoolKind as ApiPoolKind, RulesProvider,
    SecretTrigger as ApiTrigger, SecretTriggerCtx as ApiCtx, SecretTriggerInfo as ApiTriggerInfo,
};
use crate::card_id::strip_set_prefix;
use crate::cards_db::CardData;
use crate::types::OracleKind;

use crate::rules::deck_affect::DeckAffectRule;
use crate::rules::deck_model::SideboardKind;
use crate::rules::gen_pool::GenPoolFilter;
use crate::rules::pools::{DeckListRule, DrawPoolFilter, HandCondition, PoolKind};
use crate::rules::secrets::{RelatedCardLite, SecretTrigger, SecretTriggerCtx, SecretTriggerInfo};
use crate::rules::special_counters::{
    PlayerCounterTagKind, LIBRAM_REDUCTION_ON_DEATH, LIBRAM_REDUCTION_ON_PLAY,
};
use crate::rules::RuleSet;

/// trait 侧触发枚举 → 规则层触发枚举（同集同名）。
fn trigger_in(t: ApiTrigger) -> SecretTrigger {
    match t {
        ApiTrigger::MinionPlayed => SecretTrigger::MinionPlayed,
        ApiTrigger::SpellPlayed => SecretTrigger::SpellPlayed,
        ApiTrigger::AttackHero => SecretTrigger::AttackHero,
        ApiTrigger::AttackHeroByMinion => SecretTrigger::AttackHeroByMinion,
        ApiTrigger::AttackMinion => SecretTrigger::AttackMinion,
        ApiTrigger::AttackByMinion => SecretTrigger::AttackByMinion,
        ApiTrigger::AttackAny => SecretTrigger::AttackAny,
        ApiTrigger::OppMinionDied => SecretTrigger::OppMinionDied,
        ApiTrigger::EndMyTurn => SecretTrigger::EndMyTurn,
        ApiTrigger::CardDrawn => SecretTrigger::CardDrawn,
        ApiTrigger::CardPlayed => SecretTrigger::CardPlayed,
        ApiTrigger::MinionDealtDamage => SecretTrigger::MinionDealtDamage,
        ApiTrigger::OwnerTurnStart => SecretTrigger::OwnerTurnStart,
        ApiTrigger::HeroPowerUsed => SecretTrigger::HeroPowerUsed,
        ApiTrigger::SpellTargetsMinion => SecretTrigger::SpellTargetsMinion,
    }
}

/// 规则层触发枚举 → trait 侧（`secret_trigger_info` 的 `triggers` 用）。
fn trigger_out(t: SecretTrigger) -> ApiTrigger {
    match t {
        SecretTrigger::MinionPlayed => ApiTrigger::MinionPlayed,
        SecretTrigger::SpellPlayed => ApiTrigger::SpellPlayed,
        SecretTrigger::AttackHero => ApiTrigger::AttackHero,
        SecretTrigger::AttackHeroByMinion => ApiTrigger::AttackHeroByMinion,
        SecretTrigger::AttackMinion => ApiTrigger::AttackMinion,
        SecretTrigger::AttackByMinion => ApiTrigger::AttackByMinion,
        SecretTrigger::AttackAny => ApiTrigger::AttackAny,
        SecretTrigger::OppMinionDied => ApiTrigger::OppMinionDied,
        SecretTrigger::EndMyTurn => ApiTrigger::EndMyTurn,
        SecretTrigger::CardDrawn => ApiTrigger::CardDrawn,
        SecretTrigger::CardPlayed => ApiTrigger::CardPlayed,
        SecretTrigger::MinionDealtDamage => ApiTrigger::MinionDealtDamage,
        SecretTrigger::OwnerTurnStart => ApiTrigger::OwnerTurnStart,
        SecretTrigger::HeroPowerUsed => ApiTrigger::HeroPowerUsed,
        SecretTrigger::SpellTargetsMinion => ApiTrigger::SpellTargetsMinion,
    }
}

/// trait 侧条件上下文 → 规则层条件上下文（逐字段搬运，14 项）。
fn secret_ctx(c: &ApiCtx) -> SecretTriggerCtx {
    SecretTriggerCtx {
        owner_minions_in_play: c.owner_minions_in_play,
        owner_board_occupancy: c.owner_board_occupancy,
        actor_minions_in_play: c.actor_minions_in_play,
        owner_hand_size: c.owner_hand_size,
        actor_cards_played_this_turn: c.actor_cards_played_this_turn,
        actor_cards_drawn_this_turn: c.actor_cards_drawn_this_turn,
        played_entered_hand_this_turn: c.played_entered_hand_this_turn,
        target_has_divine_shield: c.target_has_divine_shield,
        attacker_is_hero: c.attacker_is_hero,
        died_has_deathrattle: c.died_has_deathrattle,
        is_actor_turn: c.is_actor_turn,
        owner_has_unknown_in_play: c.owner_has_unknown_in_play,
        minion_damage_dealt: c.minion_damage_dealt,
        owner_hero_damaged_this_turn: c.owner_hero_damaged_this_turn,
    }
}

fn trigger_info_out(info: SecretTriggerInfo) -> ApiTriggerInfo {
    ApiTriggerInfo {
        triggers: info.triggers.into_iter().map(trigger_out).collect(),
        manual_only: info.manual_only,
        conditional: info.conditional,
    }
}

fn pool_kind_out(kind: PoolKind) -> ApiPoolKind {
    match kind {
        PoolKind::Resurrect => ApiPoolKind::Resurrect,
        PoolKind::Deathrattle => ApiPoolKind::Deathrattle,
        PoolKind::Murloc => ApiPoolKind::Murloc,
        PoolKind::Mech => ApiPoolKind::Mech,
        PoolKind::Taunt => ApiPoolKind::Taunt,
    }
}

fn tag_kind_out(kind: PlayerCounterTagKind) -> ApiTagKind {
    use PlayerCounterTagKind as K;
    match kind {
        K::Corpses => ApiTagKind::Corpses,
        K::CorpsesSpent => ApiTagKind::CorpsesSpent,
        K::Excavate => ApiTagKind::Excavate,
        K::MaxResources => ApiTagKind::MaxResources,
        K::OverloadOwed => ApiTagKind::OverloadOwed,
        K::OverloadLocked => ApiTagKind::OverloadLocked,
        K::OverloadGame => ApiTagKind::OverloadGame,
        K::HeroPower => ApiTagKind::HeroPower,
        K::Jade => ApiTagKind::Jade,
        K::Invoke => ApiTagKind::Invoke,
        K::CthunAtk => ApiTagKind::CthunAtk,
        K::CthunHp => ApiTagKind::CthunHp,
        K::CthunEye => ApiTagKind::CthunEye,
        K::CthunBody => ApiTagKind::CthunBody,
        K::CthunMaw => ApiTagKind::CthunMaw,
        K::CthunHeart => ApiTagKind::CthunHeart,
        K::Imbue => ApiTagKind::Imbue,
        K::Starship => ApiTagKind::Starship,
        K::Herald => ApiTagKind::Herald,
        K::CthunAbilities => ApiTagKind::CthunAbilities,
        K::Healed => ApiTagKind::Healed,
        K::LeylineTrigger => ApiTagKind::LeylineTrigger,
        K::Asteroid => ApiTagKind::Asteroid,
        K::AnimalCompanion => ApiTagKind::AnimalCompanion,
    }
}

/// `CardData` → [`RelatedCardLite`]（只取判定用到的三项）。
fn related_lite(card: &CardData) -> RelatedCardLite {
    RelatedCardLite {
        id: card.id.clone(),
        card_type: card.card_type.clone(),
        mechanics: card.mechanics.clone().unwrap_or_default(),
    }
}

/// 常量表查询（TS `LIBRAM_REDUCTION_ON_PLAY[stripSetPrefix(id)]`）。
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
        // TS 的 `Number.POSITIVE_INFINITY`（未登记）已在 RuleSet 侧变成 None；
        // 负数 / 溢出同样按「不封顶」处理，绝不把上限截成 0 导致整条记录被跳过。
        RuleSet::held_oracle_cap(self, card_id).and_then(|cap| usize::try_from(cap).ok())
    }

    fn secrets_eliminated_by(&self, trigger: ApiTrigger, ctx: &ApiCtx) -> Vec<String> {
        RuleSet::secrets_eliminated_by(self, trigger_in(trigger), Some(&secret_ctx(ctx)))
    }

    fn normalize_secret_id(&self, card_id: &str) -> String {
        RuleSet::normalize_secret_id(self, card_id)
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

    fn secret_trigger_info(&self, normalized_card_id: &str) -> ApiTriggerInfo {
        trigger_info_out(RuleSet::secret_trigger_info(self, normalized_card_id))
    }

    fn player_counter_tag(&self, tag: &str) -> Option<ApiTagKind> {
        self.special_counters()
            .player_counter_tags()
            .get(tag)
            .copied()
            .map(tag_kind_out)
    }

    fn counter_table_contains(&self, table: CounterTable, card_id: &str) -> bool {
        self.special_counters()
            .table(table.as_key())
            .contains(strip_set_prefix(card_id))
    }

    fn libram_reduction_on_play(&self, card_id: &str) -> Option<i64> {
        libram_per(&LIBRAM_REDUCTION_ON_PLAY, card_id)
    }

    fn libram_reduction_on_death(&self, card_id: &str) -> Option<i64> {
        libram_per(&LIBRAM_REDUCTION_ON_DEATH, card_id)
    }

    fn pool_kind_of(&self, card_id: &str) -> Option<ApiPoolKind> {
        RuleSet::pool_kind_of(self, card_id).map(pool_kind_out)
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

    fn player_effect_of(
        &self,
        card_id: &str,
    ) -> Option<&crate::rules::deck_affect::PlayerEffectRule> {
        self.deck_affect().player_effect_of(card_id)
    }

    fn copies_from_opponent(&self, creator_card_id: &str) -> bool {
        self.deck_affect().copies_from_opponent(creator_card_id)
    }

    fn enchantment_grants_mechanic(&self, enchantment_id: &str, mechanic: &str) -> bool {
        self.deck_affect().grants_mechanic(enchantment_id, mechanic)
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
    use super::{secret_ctx, trigger_in, trigger_out, ApiCtx, ApiTrigger};
    use crate::rules::secrets::SECRET_TRIGGERS_ALL;
    use crate::rules::special_counters::COUNTER_TABLE_NAMES;
    use crate::rules::RuleSet;
    use crate::tracker::rules_api::{CounterTable, RulesProvider, COUNTER_TABLES_ALL};
    use crate::types::OracleKind;
    use std::path::PathBuf;

    fn repo_rules_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules")
    }

    /// 44 张表的枚举名与 JSON 键同集同序：任一侧加表而另一侧忘了加，这里就红。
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

    #[test]
    fn trigger_round_trips_for_every_variant() {
        for t in SECRET_TRIGGERS_ALL {
            assert_eq!(trigger_in(trigger_out(t)), t);
        }
        // trait 侧的 15 个变体也各走一遍（两边同集）
        for t in [
            ApiTrigger::MinionPlayed,
            ApiTrigger::SpellPlayed,
            ApiTrigger::AttackHero,
            ApiTrigger::AttackHeroByMinion,
            ApiTrigger::AttackMinion,
            ApiTrigger::AttackByMinion,
            ApiTrigger::AttackAny,
            ApiTrigger::OppMinionDied,
            ApiTrigger::EndMyTurn,
            ApiTrigger::CardDrawn,
            ApiTrigger::CardPlayed,
            ApiTrigger::MinionDealtDamage,
            ApiTrigger::OwnerTurnStart,
            ApiTrigger::HeroPowerUsed,
            ApiTrigger::SpellTargetsMinion,
        ] {
            assert_eq!(trigger_in(t).as_str(), t.as_str());
        }
    }

    /// 14 个字段逐个单独置位：漏搬一个字段这里就红。
    #[test]
    fn ctx_shapes_match_field_by_field() {
        /// 「字段名 → 置位器」：14 个字段各一条。
        type Setter = (&'static str, fn(&mut ApiCtx));
        let setters: [Setter; 14] = [
            ("ownerMinionsInPlay", |c| c.owner_minions_in_play = Some(3)),
            ("ownerBoardOccupancy", |c| c.owner_board_occupancy = Some(3)),
            ("actorMinionsInPlay", |c| c.actor_minions_in_play = Some(3)),
            ("ownerHandSize", |c| c.owner_hand_size = Some(3)),
            ("actorCardsPlayedThisTurn", |c| {
                c.actor_cards_played_this_turn = Some(3);
            }),
            ("actorCardsDrawnThisTurn", |c| {
                c.actor_cards_drawn_this_turn = Some(3);
            }),
            ("playedEnteredHandThisTurn", |c| {
                c.played_entered_hand_this_turn = Some(true);
            }),
            ("targetHasDivineShield", |c| {
                c.target_has_divine_shield = Some(true);
            }),
            ("attackerIsHero", |c| c.attacker_is_hero = Some(true)),
            ("diedHasDeathrattle", |c| {
                c.died_has_deathrattle = Some(true);
            }),
            ("isActorTurn", |c| c.is_actor_turn = Some(true)),
            ("ownerHasUnknownInPlay", |c| {
                c.owner_has_unknown_in_play = Some(true);
            }),
            ("minionDamageDealt", |c| c.minion_damage_dealt = Some(3)),
            ("ownerHeroDamagedThisTurn", |c| {
                c.owner_hero_damaged_this_turn = Some(true);
            }),
        ];
        let base = secret_ctx(&ApiCtx::default());
        for (name, set) in setters {
            let mut api = ApiCtx::default();
            set(&mut api);
            let converted = secret_ctx(&api);
            assert_ne!(converted, base, "{name} 没有搬过去");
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
            p.secret_trigger_info("FP1_020").manual_only,
            "复活术（FP1_020）在 manualOnly 表内"
        );
        assert!(
            !p.secrets_eliminated_by(ApiTrigger::MinionPlayed, &ApiCtx::default())
                .is_empty(),
            "打出随从应能排除若干奥秘"
        );
    }

    /// TD-E-109：此前写死在 tracker 里的卡号现在都从仓库规则表读出来（接线 + 条目各一条）。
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
