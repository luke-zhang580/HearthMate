use crate::card_id::{strip_set_prefix, AMALGAM_OF_THE_DEEP};
use crate::events::PlayResolution;
use crate::rules::gen_pool::GenPoolFilter;
use hm_contract::types::{DynamicRelatedVM, MatchSide};
use indexmap::IndexSet;

use super::constructed::ZoneEv;
use super::session::AmalgamPlay;
use super::Tracker;

impl Tracker {
    pub(super) fn amalgam_play(&self, ev: &ZoneEv<'_>) -> Option<AmalgamPlay> {
        if strip_set_prefix(ev.card_id) != AMALGAM_OF_THE_DEEP
            || ev.synthesized_snapshot
            || ev.block_ctx.in_game_reset
            || matches!(
                ev.block_ctx.play_target.resolution(),
                PlayResolution::Sealed {
                    countered: true,
                    ..
                }
            )
        {
            return None;
        }
        Some(AmalgamPlay {
            targets: ev.block_ctx.amalgam_play_targets.clone()?,
            hero: self.generation_hero(ev.controller),
        })
    }

    pub(super) fn amalgam_related<'a>(
        &self,
        source: &str,
        side: MatchSide,
        hero: &super::session::GenerationHero,
        targets: impl IntoIterator<Item = &'a str>,
    ) -> Option<DynamicRelatedVM> {
        if !self.supports_opponent_creator_pool() {
            return None;
        }
        let races: IndexSet<_> = targets
            .into_iter()
            .filter_map(|id| self.cards.get_by_alias(id))
            .filter_map(|card| card.races.as_ref())
            .flatten()
            .map(String::as_str)
            .filter(|&race| !matches!(race, "" | "NONE" | "INVALID"))
            .collect();
        if races.is_empty() {
            return None;
        }
        let all = races.contains("ALL");
        let filter = GenPoolFilter {
            card_type: Some("MINION".into()),
            has_race: all.then_some(true),
            races: (!all).then(|| races.into_iter().map(str::to_owned).collect()),
            ..GenPoolFilter::default()
        };
        hero.class.as_ref()?;
        self.related_filter_for_hero(source, &filter, side, hero, None)
    }
}
