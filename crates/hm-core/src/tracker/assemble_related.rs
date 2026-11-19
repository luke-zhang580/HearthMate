//! Resolve the two reviewed halves independently. Unknown definitions never borrow printed pools.

use crate::rules::assemble::AssembleRelation;
use hm_contract::types::{CardDynamicPartVM, CardQueryContext};

use super::assemble::Half;
use super::session::PlayedPoolEvidence;
use super::{card_details::CardRelatedContext, Tracker};

impl Tracker {
    pub(super) fn resolve_assembled_relations(
        &self,
        id: &str,
        query: &CardQueryContext,
        played_pool: Option<&PlayedPoolEvidence>,
        result: &mut CardRelatedContext,
    ) {
        result.effect_id = None;
        let mut parts = Vec::new();
        let halves = query
            .entity_id
            .and_then(|eid| self.detail_assembled_halves(eid));
        let offered = query
            .entity_id
            .filter(|eid| self.live_assemble_preview(*eid).is_none())
            .and_then(|eid| self.assemble_choice_half(eid));
        for half in 0..2 {
            if offered.is_some_and(|n| usize::from(n) != half + 1) {
                continue;
            }
            let source = match Half::of(halves.map_or(0, |h| h[half])) {
                Half::Open | Half::Invalid => continue,
                Half::Dbf(dbf) => self.cards.get_by_dbf(dbf),
                Half::Own => self.cards.get_by_alias(id),
            };
            let Some(source) = source else { continue };
            let Some(table) = self
                .rules
                .assemble()
                .filter(|t| t.relations_reviewed(&source.id))
            else {
                continue;
            };
            let Some(component) = table.components.get(&source.id) else {
                continue;
            };
            let rule = table.relation_override(&source.id);
            let static_half = rule.map_or(Some(2), |r| r.static_half);
            if static_half == Some((half + 1) as u8) {
                result.effect_id = Some(source.id.clone());
            }
            let default = [AssembleRelation::Printed];
            let relations = rule.map_or_else(
                || if half == 1 { default.as_slice() } else { &[] },
                |r| r.halves[half].as_slice(),
            );
            for relation in relations {
                let dynamic = match relation {
                    AssembleRelation::Printed if source.id == id && played_pool.is_some() => {
                        played_pool.and_then(|evidence| self.played_pool_related(id, evidence))
                    }
                    AssembleRelation::Printed => {
                        self.dynamic_related_for(&source.id, query.side, query.entity_id)
                    }
                    AssembleRelation::Pool {
                        filter,
                        presentation,
                        affect,
                    } => self
                        .related_filter(&source.id, filter, query.side, query.entity_id)
                        .map(|mut pool| {
                            pool.kind = *presentation;
                            pool.affect_kind = *affect;
                            pool
                        }),
                    // 过滤器取该组件自己生成池条目的那支分支；分支不存在时装表已留痕，这里不出。
                    AssembleRelation::GenPoolBranch {
                        branch,
                        presentation,
                        affect,
                    } => self
                        .rules
                        .gen_pool_of(&source.id)
                        .and_then(|f| f.branches.as_deref())
                        .and_then(|branches| branches.iter().find(|b| &b.label == branch))
                        .and_then(|b| {
                            self.related_filter(&source.id, &b.filter, query.side, query.entity_id)
                        })
                        .map(|mut pool| {
                            pool.kind = *presentation;
                            pool.affect_kind = *affect;
                            pool
                        }),
                };
                if let Some(dynamic) = dynamic {
                    parts.push(CardDynamicPartVM {
                        source: source.to_lite(),
                        half: (half + 1) as u8,
                        label: [component.en[half].clone(), component.zh[half].clone()],
                        dynamic,
                    });
                }
            }
        }
        result.dynamic_parts = Some(parts);
    }
}
