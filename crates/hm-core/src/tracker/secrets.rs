//! `archive/electron-ts:src/main/trackerSecrets.ts` 的机械翻译：候选池的手动排除状态与 `SecretVM`。
//!
//! 触发 / 排除的事件处理在 [`super::constructed`]。

use indexmap::IndexSet;

use crate::types::{CardLiteVM, SecretCardVM, SecretVM};

use super::Tracker;

impl Tracker {
    /// 手动排除/恢复某个奥秘候选（TS `toggleSecret`）。
    pub fn toggle_secret(&mut self, card_id: &str) {
        let nid = self.rules.normalize_secret_id(card_id);
        if self.cs.secret_manual_excluded.contains(&nid) {
            self.cs.secret_manual_excluded.shift_remove(&nid);
        } else {
            self.cs.secret_manual_excluded.insert(nid);
        }
        self.fire_change();
    }

    /// TS `secretVM`（VM 键名是 `secrets`，故方法名取复数）。
    #[must_use]
    pub fn secrets_vm(&self) -> Option<SecretVM> {
        if self.cs.active_secrets.is_empty() {
            return None;
        }
        let klass = self.class_of_player(self.resolve_opp_pid(None));
        let format = self.constructed_format();
        let pool = klass
            .as_deref()
            .map(|k| self.cards.secrets_of_class(k, format))
            .unwrap_or_default();
        let pool_ids: Vec<String> = pool.iter().map(|c| c.id.clone()).collect();
        // 身份已知的在场奥秘：同名奥秘不可同时在场，其余未知奥秘都排除它们（CR-48）
        let known_ids: Vec<String> = self
            .cs
            .opp_known_secrets
            .iter()
            .filter(|(eid, _)| self.cs.active_secrets.contains_key(*eid))
            .map(|(_, card_id)| self.rules.normalize_secret_id(card_id))
            .collect();
        // 身份已知的奥秘（被偷走的我方奥秘）不参与候选推断
        let sets: Vec<IndexSet<String>> = self
            .cs
            .active_secrets
            .iter()
            .filter(|(eid, _)| !self.cs.opp_known_secrets.contains_key(*eid))
            .map(|(eid, elim)| {
                let mut elim = elim.clone();
                elim.extend(known_ids.iter().cloned());
                let Some(creator) = self.cs.secret_creators.get(eid) else {
                    return elim;
                };
                let related = self.cards.related_groups_of(creator);
                let allowed = self.rules.secret_ids_from_related_cards(&related.tokens);
                let extra = self
                    .rules
                    .secret_source_eliminations(&pool_ids, allowed.as_deref());
                if extra.is_empty() {
                    return elim;
                }
                let mut merged = elim;
                for id in extra {
                    merged.insert(id);
                }
                merged
            })
            .collect();
        // 全部活跃奥秘身份已知时无候选可猜
        let candidates: Vec<SecretCardVM> = if sets.is_empty() {
            Vec::new()
        } else {
            pool.iter()
                .map(|c| {
                    let nid = self.rules.normalize_secret_id(&c.id);
                    let eliminated_everywhere = sets.iter().all(|s| s.contains(&nid));
                    let manual = self.cs.secret_manual_excluded.contains(&nid);
                    let info = self.rules.secret_trigger_info(&nid);
                    SecretCardVM {
                        card_id: c.id.clone(),
                        name: c.name.clone(),
                        cost: c.cost,
                        possible: !manual && !eliminated_everywhere,
                        triggers: (!info.triggers.is_empty()).then(|| {
                            info.triggers
                                .iter()
                                .map(|t| t.as_str().to_string())
                                .collect()
                        }),
                        manual_only: info.manual_only.then_some(true),
                        conditional: info.conditional.then_some(true),
                        manual: manual.then_some(true),
                    }
                })
                .collect()
        };
        let known: Vec<CardLiteVM> = self
            .cs
            .opp_known_secrets
            .values()
            .map(|card_id| {
                let card = self
                    .cards
                    .get(card_id)
                    .or_else(|| self.cards.get_by_alias(card_id));
                CardLiteVM {
                    card_id: card_id.clone(),
                    name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                    cost: card.map_or(0, |c| c.cost),
                    ..CardLiteVM::default()
                }
            })
            .collect();
        Some(SecretVM {
            count: self.cs.active_secrets.len() as i64,
            candidates,
            known: (!known.is_empty()).then_some(known),
        })
    }
}
