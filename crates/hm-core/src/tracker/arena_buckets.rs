//! 竞技场 / 地下竞技场对手「推测传说卡牌包（Arena Legendary Buckets）」反推引擎。
//!
//! 参考 Firestone `20.0.12` `inferArenaLegendaryBucketMaybes`，比较时归一复刻，展示保留原卡号。
//! 1. 按对手职业筛选（忽略 `"ALL"` 聚合行），按 `legendaryCardId + sorted(packageCardIds)` 合并重复变体并累加 `offered`；
//!    同一传说多变体时过滤 `offered < 5` 或占比 `< 20%` 的长尾（全过滤时回落保留全部）。
//! 2. 剩余未知牌库槽位 `unknown_deck_slots == 0`（含对手牌库已空）时收敛为空。
//! 3. 三层反推：
//!    - 高置信 Tier 1：已见主传说卡（`narrow` 消除多变体歧义）；
//!    - 高置信 Tier 2：已见非主传说但在礼包中的传说卡；
//!    - 若完整单选统计表明配牌只能从礼包获得，取对应候选组的交集；否则走普通低置信评分。
//! 4. 槽位预算守卫：若 `unseen(chosen) + unseen(low) > unknown_deck_slots`，丢弃 `low` 而保留 `chosen`。
//! 5. 输出每张牌的 `known_not_in_deck`（已在牌库外现身即置灰压暗）。

use super::Tracker;
use crate::card_id::strip_set_prefix;
use hm_contract::game_type::{is_arena_type, GameType};
use hm_contract::types::{ArenaLegendaryBucketCardVM, ArenaLegendaryBucketVM, OppHandOrigin};
use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Firestone `MIN_OFFERS = 5`。
const MIN_OFFERS: u64 = 5;
/// Firestone `MIN_SHARE = 0.2`（精确整数判断：`offered * 5 >= total`）。
const MIN_SHARE_DENOM: u128 = 5;
/// 双职业竞技场场景 ID（与 `shatter.rs::DUAL_CLASS_ARENA_SCENARIO` 一致）。
const DUAL_CLASS_ARENA_SCENARIO: i64 = 5505;

/// 云端单条竞技场传说组记录（`arena/stats/legendary-buckets/{mode}/last-patch.gz.json`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaLegendaryBucketSpec {
    pub legendary_card_id: String,
    #[serde(default)]
    pub package_card_ids: Vec<String>,
    pub player_class: String,
    #[serde(default)]
    pub offered: u64,
}

/// 同一模式的传说组与单选统计必须一起发布。没有可信单选样本时仅使用旧版评分。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ArenaBucketReference {
    buckets: Vec<ArenaLegendaryBucketSpec>,
    bucket_only: IndexSet<String>,
}

impl ArenaBucketReference {
    #[must_use]
    pub fn new(buckets: Vec<ArenaLegendaryBucketSpec>, standalone: &[String]) -> Self {
        let offered: IndexSet<&str> = standalone
            .iter()
            .map(|id| strip_set_prefix(id))
            .filter(|id| !id.is_empty())
            .collect();
        let bucket_only = if offered.is_empty() {
            IndexSet::new()
        } else {
            buckets
                .iter()
                .flat_map(|b| &b.package_card_ids)
                .map(|id| strip_set_prefix(id))
                .filter(|id| !id.is_empty() && !offered.contains(*id))
                .map(str::to_owned)
                .collect()
        };
        Self {
            buckets,
            bucket_only,
        }
    }
}

#[derive(Debug, Clone)]
struct KeptBucket {
    legendary_card_id: String,
    package_card_ids: Vec<String>,
    /// 主传说卡在前，随后为去重保序的配牌。
    cards: Vec<String>,
    display_ids: Vec<String>,
    offered: u64,
    key: String,
}

impl KeptBucket {
    fn contains_card(&self, card_id: &str) -> bool {
        self.cards.iter().any(|c| c == card_id)
    }

    fn stable_vm_id(&self) -> String {
        let mut sorted = self.cards.clone();
        sorted.sort_unstable();
        format!("{}|{}", self.legendary_card_id, sorted.join(","))
    }
}

/// 纯函数反推结果。
#[derive(Debug, Clone, PartialEq, Eq)]
struct InferredArenaLegendaryBucket {
    pub id: String,
    pub legendary_card_id: String,
    /// `(card_id, known_not_in_deck)`，保持主传说在前、配牌在后的包内顺序。
    pub cards: Vec<(String, bool)>,
}

fn keep_buckets(buckets: &[ArenaLegendaryBucketSpec], classes: &[String]) -> Vec<KeptBucket> {
    let class_set: IndexSet<String> = classes
        .iter()
        .map(|c| c.trim().to_ascii_uppercase())
        .filter(|c| !c.is_empty() && c != "ALL" && c != "NEUTRAL")
        .collect();
    if class_set.is_empty() {
        return Vec::new();
    }

    let mut merged: IndexMap<String, KeptBucket> = IndexMap::new();
    for b in buckets {
        if b.legendary_card_id.is_empty() {
            continue;
        }
        let cls = b.player_class.trim().to_ascii_uppercase();
        if !class_set.contains(&cls) {
            continue;
        }
        let face = strip_set_prefix(&b.legendary_card_id);
        let mut sorted_pkg: Vec<&str> = b
            .package_card_ids
            .iter()
            .map(|id| strip_set_prefix(id))
            .filter(|id| !id.is_empty())
            .collect();
        sorted_pkg.sort_unstable();
        let merge_key = format!("{face}|{}", sorted_pkg.join(","));
        if let Some(existing) = merged.get_mut(&merge_key) {
            existing.offered = existing.offered.saturating_add(b.offered);
            continue;
        }
        let mut cards = Vec::with_capacity(1 + b.package_card_ids.len());
        cards.push(face.to_owned());
        let mut display_ids = vec![b.legendary_card_id.clone()];
        for id in &b.package_card_ids {
            let base = strip_set_prefix(id);
            if !base.is_empty() && !cards.iter().any(|existing| existing == base) {
                cards.push(base.to_owned());
                display_ids.push(id.clone());
            }
        }
        let key = format!("{face}|{}", cards.join(","));
        merged.insert(
            merge_key,
            KeptBucket {
                legendary_card_id: face.to_owned(),
                package_card_ids: sorted_pkg.into_iter().map(str::to_owned).collect(),
                cards,
                display_ids,
                offered: b.offered,
                key,
            },
        );
    }

    let mut by_face: IndexMap<String, Vec<KeptBucket>> = IndexMap::new();
    for bucket in merged.into_values() {
        by_face
            .entry(bucket.legendary_card_id.clone())
            .or_default()
            .push(bucket);
    }

    let mut kept = Vec::new();
    for (_, list) in by_face {
        if list.len() == 1 {
            kept.extend(list);
            continue;
        }
        let total: u128 = list.iter().map(|b| u128::from(b.offered)).sum();
        let survivors: Vec<KeptBucket> = list
            .iter()
            .filter(|b| {
                b.offered >= MIN_OFFERS
                    && (total == 0 || u128::from(b.offered) * MIN_SHARE_DENOM >= total)
            })
            .cloned()
            .collect();
        if survivors.is_empty() {
            kept.extend(list);
        } else {
            kept.extend(survivors);
        }
    }
    kept
}

fn narrow<'a>(packages: Vec<&'a KeptBucket>, seen_set: &IndexSet<&str>) -> Vec<&'a KeptBucket> {
    let mut current = packages;
    for card_id in seen_set {
        let matching: Vec<&'a KeptBucket> = current
            .iter()
            .copied()
            .filter(|b| b.contains_card(card_id))
            .collect();
        if !matching.is_empty() && matching.len() < current.len() {
            current = matching;
        }
    }
    current
}

fn add_packages<'a>(target: &mut Vec<&'a KeptBucket>, additions: Vec<&'a KeptBucket>) {
    for b in additions {
        if !target.iter().any(|existing| existing.key == b.key) {
            target.push(b);
        }
    }
}

fn low_confidence_packages<'a>(
    kept: &'a [KeptBucket],
    chosen: &[&'a KeptBucket],
    unexplained: &[&str],
    single_card_starts_a_guess: bool,
) -> Vec<&'a KeptBucket> {
    if unexplained.is_empty() {
        return Vec::new();
    }
    let already_chosen = |b: &KeptBucket| chosen.iter().any(|c| c.key == b.key);

    if single_card_starts_a_guess {
        let mut unique_hosts: Vec<&'a KeptBucket> = Vec::new();
        for card_id in unexplained {
            let hosts: Vec<&'a KeptBucket> = kept
                .iter()
                .filter(|b| !already_chosen(b) && b.contains_card(card_id))
                .collect();
            if hosts.len() == 1 {
                add_packages(&mut unique_hosts, hosts);
            }
        }
        if !unique_hosts.is_empty() {
            return unique_hosts;
        }
    }

    let mut scored: Vec<(&'a KeptBucket, usize)> = Vec::new();
    let mut best = 0usize;
    for b in kept {
        if already_chosen(b) {
            continue;
        }
        let score = unexplained.iter().filter(|id| b.contains_card(id)).count();
        if score > 0 {
            best = best.max(score);
            scored.push((b, score));
        }
    }
    if best == 0 {
        return Vec::new();
    }
    let tied: Vec<&'a KeptBucket> = scored
        .into_iter()
        .filter_map(|(b, score)| (score == best).then_some(b))
        .collect();
    if best == 1 && (tied.len() > 1 || !single_card_starts_a_guess) {
        return Vec::new();
    }
    tied
}

fn unseen_count(packages: &[&KeptBucket], gone: &IndexSet<&str>) -> usize {
    packages
        .iter()
        .map(|b| {
            b.cards
                .iter()
                .filter(|id| !gone.contains(id.as_str()))
                .count()
        })
        .sum()
}

/// 竞技场对手传说卡牌包核心反推纯函数。
#[must_use]
fn infer_arena_legendary_buckets<F>(
    reference: &ArenaBucketReference,
    classes: &[String],
    seen_original_card_ids: &[String],
    cards_still_in_deck: &[String],
    unknown_deck_slots: usize,
    is_legendary: F,
) -> Vec<InferredArenaLegendaryBucket>
where
    F: Fn(&str) -> bool,
{
    if unknown_deck_slots == 0 {
        return Vec::new();
    }
    let kept = keep_buckets(&reference.buckets, classes);
    if kept.is_empty() {
        return Vec::new();
    }

    let mut seen_set = IndexSet::new();
    let mut legendary = IndexSet::new();
    for id in seen_original_card_ids.iter().filter(|id| !id.is_empty()) {
        let key = strip_set_prefix(id);
        seen_set.insert(key);
        if is_legendary(id) {
            legendary.insert(key);
        }
    }
    if seen_set.is_empty() {
        return Vec::new();
    }
    let still_in_deck: IndexSet<&str> = cards_still_in_deck
        .iter()
        .map(|id| strip_set_prefix(id))
        .collect();
    let gone: IndexSet<&str> = seen_set
        .iter()
        .copied()
        .filter(|id| !still_in_deck.contains(*id))
        .collect();

    // Tier 1: 高置信 —— 已见主传说卡
    let mut chosen: Vec<&KeptBucket> = Vec::new();
    for card_id in &seen_set {
        let faces: Vec<&KeptBucket> = kept
            .iter()
            .filter(|b| b.legendary_card_id == *card_id)
            .collect();
        if !faces.is_empty() {
            add_packages(&mut chosen, narrow(faces, &seen_set));
        }
    }

    // Tier 2: 高置信 —— 已见非主传说但在礼包中的传说卡
    for card_id in &legendary {
        if kept.iter().any(|b| b.legendary_card_id == *card_id) {
            continue;
        }
        if chosen.iter().any(|b| b.contains_card(card_id)) {
            continue;
        }
        let hosts: Vec<&KeptBucket> = kept
            .iter()
            .filter(|b| b.package_card_ids.iter().any(|p| p == card_id))
            .collect();
        if !hosts.is_empty() {
            add_packages(&mut chosen, narrow(hosts, &seen_set));
        }
    }

    // Tier 3: 低置信 —— 未被已选包解释的非传说原始牌库牌
    let unexplained: Vec<&str> = seen_set
        .iter()
        .copied()
        .filter(|id| !legendary.contains(*id) && !chosen.iter().any(|b| b.contains_card(id)))
        .collect();
    // 同一组里的候选互斥，按每个候选单独核算未知槽位。独立证据可指向多个不同的包。
    let mut alternatives: Vec<Vec<&KeptBucket>> = Vec::new();
    for id in unexplained
        .iter()
        .filter(|id| reference.bucket_only.contains(**id))
    {
        let hosts: Vec<_> = kept.iter().filter(|b| b.contains_card(id)).collect();
        if hosts.is_empty() {
            continue;
        }
        if let Some(group) = alternatives
            .iter_mut()
            .find(|g| g.iter().any(|b| b.contains_card(id)))
        {
            group.retain(|b| b.contains_card(id));
        } else {
            alternatives.push(hosts);
        }
    }
    let low = if alternatives.is_empty() {
        low_confidence_packages(&kept, &chosen, &unexplained, chosen.is_empty())
    } else {
        for mut group in alternatives {
            group.retain(|b| {
                b.cards
                    .iter()
                    .filter(|id| !seen_set.contains(id.as_str()))
                    .count()
                    <= unknown_deck_slots
            });
            add_packages(&mut chosen, group);
        }
        Vec::new()
    };

    let shown = if unseen_count(&chosen, &gone) + unseen_count(&low, &gone) > unknown_deck_slots {
        chosen
    } else {
        let mut all = chosen;
        add_packages(&mut all, low);
        all
    };

    shown
        .into_iter()
        .map(|b| InferredArenaLegendaryBucket {
            id: b.stable_vm_id(),
            legendary_card_id: b.display_ids[0].clone(),
            cards: b
                .cards
                .iter()
                .zip(&b.display_ids)
                .map(|(id, display)| (display.clone(), gone.contains(id.as_str())))
                .collect(),
        })
        .collect()
}

impl Tracker {
    /// 注入云端竞技场 / 地下竞技场传说卡牌包参考表。
    pub fn set_arena_legendary_buckets(
        &mut self,
        normal: Arc<Vec<ArenaLegendaryBucketSpec>>,
        underground: Arc<Vec<ArenaLegendaryBucketSpec>>,
    ) {
        self.set_arena_bucket_references(
            Arc::new(ArenaBucketReference::new(Arc::unwrap_or_clone(normal), &[])),
            Arc::new(ArenaBucketReference::new(
                Arc::unwrap_or_clone(underground),
                &[],
            )),
        );
    }

    pub fn set_arena_bucket_references(
        &mut self,
        normal: Arc<ArenaBucketReference>,
        underground: Arc<ArenaBucketReference>,
    ) {
        self.arena_legendary_buckets_normal = normal;
        self.arena_legendary_buckets_ug = underground;
    }

    fn opp_arena_hero_classes(&self) -> Vec<String> {
        let opp = self.resolve_opp_pid(None);
        let mut classes = Vec::new();
        if let Some(c) = self.class_of_player(opp) {
            classes.push(c);
        }
        if let Some(c) = self.current_pool_hero_class(opp) {
            classes.push(c);
        }
        if self.cs.meta.scenario_id == Some(DUAL_CLASS_ARENA_SCENARIO) {
            if let Some(power_card) = self
                .cs
                .hero_power_entity
                .get(&opp)
                .and_then(|eid| self.cs.hero_power_cards.get(eid))
                .and_then(|id| self.cards.get_by_alias(id))
            {
                let power_classes = power_card
                    .classes
                    .as_deref()
                    .filter(|list| !list.is_empty())
                    .unwrap_or(power_card.card_class.as_slice());
                classes.extend(
                    power_classes
                        .iter()
                        .filter_map(|c| {
                            crate::cards_db::card_class_code(c)
                                .and_then(crate::cards_db::card_class_name)
                        })
                        .filter(|c| *c != "NEUTRAL")
                        .map(str::to_owned),
                );
            }
        }
        classes.sort_unstable();
        classes.dedup();
        classes
    }

    /// 竞技场 / 地下竞技场对局中反推对手传说卡牌包视图。
    pub(super) fn opp_arena_legendary_buckets(&self) -> Option<Vec<ArenaLegendaryBucketVM>> {
        if self.bg.bg_mode || self.cs.history.opp_deck_imported {
            return None;
        }
        let game_type = self.cs.meta.game_type.as_deref();
        if !is_arena_type(game_type) {
            return None;
        }
        let buckets = if game_type == Some(GameType::UndergroundArena.as_str()) {
            &self.arena_legendary_buckets_ug
        } else {
            &self.arena_legendary_buckets_normal
        };
        if buckets.buckets.is_empty() {
            return None;
        }

        let deck_left = self.cs.counts.deck.opp.max(0) as usize;
        let named_in_deck = self.cs.history.deck_known.opp.len();
        let unknown_slots = deck_left.saturating_sub(named_in_deck);
        if unknown_slots == 0 {
            return None;
        }

        let classes = self.opp_arena_hero_classes();
        if classes.is_empty() {
            return None;
        }

        // 收集已暴露的对手原始牌库牌（过滤衍生 / 偷取 / 临时 / 拼装外带牌）
        let mut seen_original: Vec<String> = Vec::new();
        for (eid, id) in &self.cs.history.opp_deck_origin {
            if !id.is_empty() && !self.is_opp_originally_generated(*eid) {
                seen_original.push(id.clone());
            }
        }
        let mut still_in_deck: Vec<String> = Vec::new();
        for (eid, known) in &self.cs.history.deck_known.opp {
            if !known.card_id.is_empty()
                && !known.post_transform
                && !self.is_opp_originally_generated(*eid)
            {
                seen_original.push(known.card_id.clone());
                still_in_deck.push(known.card_id.clone());
            }
        }
        for rec in self.cs.opp_hand.values() {
            if rec.origin == OppHandOrigin::Created
                || rec.creator_card_id.is_some()
                || self.is_opp_originally_generated(rec.entity_id)
                || self
                    .cs
                    .history
                    .opp_hidden_transformed
                    .contains(&rec.entity_id)
                || self.cs.history.stolen_hand.contains(&rec.entity_id)
                || self.cs.hand_temporary.contains_key(&rec.entity_id)
            {
                continue;
            }
            if let Some(id) = rec.card_id.as_deref().filter(|id| !id.is_empty()) {
                seen_original.push(id.to_owned());
            }
        }
        for (eid, id) in &self.cs.opp_known_secrets {
            if !id.is_empty()
                && !self.is_opp_originally_generated(*eid)
                && !self.cs.history.opp_hidden_transformed.contains(eid)
                && !self.cs.secret_creators.contains_key(eid)
                && !self
                    .cs
                    .secret_hand_origins
                    .get(eid)
                    .is_some_and(|o| !o.deck_cast)
            {
                seen_original.push(id.clone());
            }
        }

        // 奥术封印或克苏恩之嗣完整结算可证明起始牌组含克苏恩，但不能断言具体牌位或已离库。
        // 如果牌本身已经现身，继续以实体位置为准。
        let cthun = crate::card_id::CTHUN_EYE_OF_THE_EMPIRE;
        if self
            .cs
            .history
            .origin_history
            .starting_cthun_owners
            .contains(&self.resolve_opp_pid(None))
            && !seen_original.iter().any(|id| strip_set_prefix(id) == cthun)
        {
            seen_original.push(cthun.to_owned());
            still_in_deck.push(cthun.to_owned());
        }

        let inferred = infer_arena_legendary_buckets(
            buckets,
            &classes,
            &seen_original,
            &still_in_deck,
            unknown_slots,
            |id| {
                self.cards
                    .get_by_alias(id)
                    .and_then(|c| c.rarity.as_deref())
                    .is_some_and(|r| r.eq_ignore_ascii_case("LEGENDARY"))
            },
        );
        if inferred.is_empty() {
            return None;
        }

        let vms = inferred
            .into_iter()
            .map(|bucket| {
                let legendary_name = self
                    .cards
                    .get_by_alias(&bucket.legendary_card_id)
                    .map_or_else(|| bucket.legendary_card_id.clone(), |c| c.name.clone());
                let cards = bucket
                    .cards
                    .into_iter()
                    .map(|(card_id, known_not_in_deck)| {
                        let card = self.cards.get_by_alias(&card_id);
                        ArenaLegendaryBucketCardVM {
                            name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                            cost: card.map_or(0, |c| c.cost),
                            rarity: card.and_then(|c| c.rarity.clone()),
                            card_id,
                            known_not_in_deck,
                        }
                    })
                    .collect();
                ArenaLegendaryBucketVM {
                    id: bucket.id,
                    legendary_card_id: bucket.legendary_card_id,
                    legendary_name,
                    cards,
                }
            })
            .collect();
        Some(vms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(face: &str, pkg: &[&str], cls: &str, offered: u64) -> ArenaLegendaryBucketSpec {
        ArenaLegendaryBucketSpec {
            legendary_card_id: face.into(),
            package_card_ids: pkg.iter().map(|s| (*s).into()).collect(),
            player_class: cls.into(),
            offered,
        }
    }

    fn s(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).into()).collect()
    }

    #[test]
    fn core_reprints_share_evidence_but_keep_the_display_identity() {
        let reference = ArenaBucketReference::new(
            vec![
                spec("CORE_LEG", &["CORE_A", "B"], "MAGE", 5),
                spec("LEG", &["B", "A"], "MAGE", 5),
                spec("OTHER", &["EDR_001"], "MAGE", 5),
            ],
            &s(&["A"]),
        );
        assert!(!reference.bucket_only.contains("A"));
        let found = infer_arena_legendary_buckets(
            &reference,
            &s(&["MAGE"]),
            &s(&["LEG", "A", "CORE_EDR_001"]),
            &s(&["CORE_A"]),
            6,
            |id| id == "LEG",
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].legendary_card_id, "CORE_LEG");
        assert_eq!(
            found[0].cards,
            vec![
                ("CORE_LEG".into(), true),
                ("CORE_A".into(), false),
                ("B".into(), false)
            ]
        );
    }

    #[test]
    fn bucket_only_cards_narrow_alternatives_before_low_confidence_scoring() {
        let rows = vec![
            spec("LEG_A", &["CORE_X", "Y"], "MAGE", 80),
            spec("LEG_B", &["X", "Z"], "MAGE", 80),
            spec("LEG_C", &["Y", "W"], "MAGE", 80),
            spec("LEG_D", &["SINGLE"], "MAGE", 80),
        ];
        let infer = |seen: &[&str], offers: &[&str], slots| {
            let reference = ArenaBucketReference::new(rows.clone(), &s(offers));
            infer_arena_legendary_buckets(&reference, &s(&["MAGE"]), &s(seen), &[], slots, |_| {
                false
            })
            .into_iter()
            .map(|b| b.legendary_card_id)
            .collect::<Vec<_>>()
        };
        assert!(infer(&["X"], &[], 10).is_empty());
        assert!(infer(&["X"], &["CORE_X"], 10).is_empty());
        assert!(infer(&["X"], &["SINGLE"], 1).is_empty());
        assert_eq!(infer(&["X"], &["SINGLE"], 2), s(&["LEG_A", "LEG_B"]));
        assert_eq!(infer(&["X", "Y", "SINGLE"], &["SINGLE"], 10), s(&["LEG_A"]));
    }

    #[test]
    fn filters_all_class_merges_duplicates_and_prunes_low_share_variants() {
        let buckets = ArenaBucketReference::new(
            vec![
                // ALL 行必须忽略
                spec("LEG_A", &["A1", "A2"], "ALL", 9999),
                // 重复顺序变体合并（offered 3 + 3 = 6）
                spec("LEG_A", &["A2", "A1"], "MAGE", 3),
                spec("LEG_A", &["A1", "A2"], "MAGE", 3),
                // 低占比噪音变体（offered=1 < 5 且 < 20%）被剔除
                spec("LEG_A", &["A1", "NOISE"], "MAGE", 1),
                // 他职业忽略
                spec("LEG_W", &["W1"], "WARRIOR", 500),
            ],
            &[],
        );
        let out =
            infer_arena_legendary_buckets(&buckets, &s(&["mage"]), &s(&["LEG_A"]), &[], 10, |id| {
                id.starts_with("LEG_")
            });
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].legendary_card_id, "LEG_A");
        assert_eq!(
            out[0].cards,
            vec![
                ("LEG_A".into(), true),
                ("A2".into(), false),
                ("A1".into(), false),
            ]
        );
    }

    #[test]
    fn narrows_multiple_variants_and_marks_still_in_deck_not_gone() {
        let buckets = ArenaBucketReference::new(
            vec![
                spec("LEG_A", &["A1", "A2"], "MAGE", 50),
                spec("LEG_A", &["A1", "A3"], "MAGE", 50),
            ],
            &[],
        );
        // A3 仍在牌库中被揭示 -> 锁定第二变体，且 A3 的 known_not_in_deck 为 false
        let out = infer_arena_legendary_buckets(
            &buckets,
            &s(&["MAGE"]),
            &s(&["LEG_A", "A3"]),
            &s(&["A3"]),
            10,
            |id| id.starts_with("LEG_"),
        );
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].cards,
            vec![
                ("LEG_A".into(), true),
                ("A1".into(), false),
                ("A3".into(), false),
            ]
        );
    }

    #[test]
    fn tier2_non_face_legendary_and_tier3_low_confidence_with_slot_budget() {
        let buckets = ArenaBucketReference::new(
            vec![
                spec("LEG_1", &["SUB_LEG", "C1"], "MAGE", 100),
                spec("LEG_2", &["UNIQ_C", "C2", "C3"], "MAGE", 100),
                spec("LEG_3", &["SHARED_C", "D1"], "MAGE", 100),
                spec("LEG_4", &["SHARED_C", "D2"], "MAGE", 100),
            ],
            &[],
        );
        // 仅见单张唯一配牌 UNIQ_C（无高置信组）-> 低置信发起猜测
        let solo = infer_arena_legendary_buckets(
            &buckets,
            &s(&["MAGE"]),
            &s(&["UNIQ_C"]),
            &[],
            10,
            |id| id.starts_with("LEG_") || id == "SUB_LEG",
        );
        assert_eq!(solo.len(), 1);
        assert_eq!(solo[0].legendary_card_id, "LEG_2");

        // 仅见共享非传说牌 SHARED_C -> 多个宿主平票且 score=1，不乱猜
        let ambig = infer_arena_legendary_buckets(
            &buckets,
            &s(&["MAGE"]),
            &s(&["SHARED_C"]),
            &[],
            10,
            |id| id.starts_with("LEG_") || id == "SUB_LEG",
        );
        assert!(ambig.is_empty());

        // 见非主传说 SUB_LEG（Tier 2 高置信）+ 仅剩 2 个未知槽位 + 见 UNIQ_C + C2（Tier 3 需要 2 槽）
        // unseen(chosen)=2, unseen(low)=2, 总计 4 > 2 -> 丢弃 low，只保留高置信 chosen！
        let tight = infer_arena_legendary_buckets(
            &buckets,
            &s(&["MAGE"]),
            &s(&["SUB_LEG", "UNIQ_C", "C2"]),
            &[],
            2,
            |id| id.starts_with("LEG_") || id == "SUB_LEG",
        );
        assert_eq!(tight.len(), 1);
        assert_eq!(tight[0].legendary_card_id, "LEG_1");

        // 牌库空（unknown_deck_slots == 0）-> 全部收敛清空
        let empty =
            infer_arena_legendary_buckets(&buckets, &s(&["MAGE"]), &s(&["LEG_1"]), &[], 0, |id| {
                id.starts_with("LEG_")
            });
        assert!(empty.is_empty());
    }
}
