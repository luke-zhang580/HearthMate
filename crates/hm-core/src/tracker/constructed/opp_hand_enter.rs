//! 对手手牌入手追踪与来源/候选池归属。

use crate::events::HandRecovery;
use hm_contract::types::{MatchSide, OppHandOrigin};

use crate::tracker::session::{CreatorPoolActor, OppHandRec};
use crate::tracker::Tracker;

use super::ZoneEv;

impl Tracker {
    /// 对手手牌逐张追踪（入手）。
    pub(super) fn track_opp_hand_enter(&mut self, ev: &ZoneEv<'_>, from_mine: bool) {
        if ev.to == "HAND" {
            if let Some(replayed) = self
                .cs
                .reconnect_opp_hand_replay
                .shift_remove(&ev.entity_id)
            {
                let mut rec = replayed;
                rec.generation_action = None;
                rec.ascent = None;
                rec.aya_coin = None;
                rec.coin_birth = None;
                rec.runic_discovery = None;
                rec.shatter = None;
                rec.health_payment_override = None;
                rec.recovered_card_id = None;
                rec.confirmed_choice = None;
                rec.tea_set_twin = None;
                rec.icebelt_draw = None;
                rec.ordered_draw = None;
                rec.played_draw_candidates = None;
                rec.tutor_draw_cost = None;
                rec.tutor_draw_cost_delta = None;
                rec.identified_by_bwonsamdi_boon = false;
                if ev.identity_changed {
                    rec.footsteps_carrier = None;
                }
                rec.unchosen_options = None;
                rec.ivory_discovery = None;
                rec.trust_fall = None;
                rec.arcanomicon_leyline = None;
                rec.reload_fully_reduced = false;
                rec.card_copy_links.clear();
                rec.copied_card_id = None;
                rec.turn_end_discount_turn = None;
                if let Some(actor) = rec.creator_pool_actor.as_mut() {
                    actor.discover_cost = None;
                    if actor
                        .displayed_source_card_id
                        .as_deref()
                        .is_some_and(crate::card_id::discovers_at_resolved_cost)
                    {
                        actor.action = None;
                    }
                    if actor.public_hand_birth.is_some_and(|birth| {
                        birth.effect == crate::card_id::PublicHandEffect::BreakoutSpell
                    }) {
                        actor.public_hand_birth = None;
                    }
                    if let Some(birth) = actor.public_hand_birth.as_mut() {
                        birth.health_payment_turn = None;
                        birth.pending_assembly_option = None;
                    }
                }
                if !ev.card_id.is_empty() {
                    rec.card_id = Some(ev.card_id.to_owned());
                }
                if rec.creator_card_id.is_none() && ev.creator_card_id.is_some() {
                    rec.creator_card_id = ev.creator_card_id.map(str::to_owned);
                }
                self.cs.opp_hand.insert(ev.entity_id, rec);
            } else {
                // 曾离开过对手牌库的非生成实体是原卡组牌：弹回手（PLAY→HAND）等回手不是「生成」，
                // 否则重打会误计 opp_not_in_deck_played；但隐藏跨侧（如死亡之握偷回先前 `opp -> me` 牌）
                // 或隐藏非牌库入场不得查询 `original_deck_entity` 泄漏 `Drawn` vs `Created`（R17.5-02）。
                let original_deck_card = !(ev.card_id.is_empty()
                    && (from_mine || ev.from != "DECK"))
                    && self.original_deck_entity(ev.entity_id, false);
                let origin = if ev.from == "CREATED" {
                    OppHandOrigin::Created
                } else if ev.during_mulligan || ev.setup_phase {
                    OppHandOrigin::Start
                } else if (ev.from == "DECK" && !from_mine) || original_deck_card {
                    OppHandOrigin::Drawn
                } else {
                    OppHandOrigin::Created
                };
                let opening_coin = self.is_opening_coin_deal(ev);
                // 发牌来源单独记录；匿名币仅用经典卡图占位，随后揭示以真实皮肤覆盖。
                let card_id = if opening_coin && ev.card_id.is_empty() {
                    Some("GAME_005".to_owned())
                } else {
                    (!ev.card_id.is_empty()).then(|| ev.card_id.to_owned())
                };
                let created_in_hand =
                    !ev.synthesized_snapshot && matches!(ev.from, "SETASIDE" | "CREATED");
                let excavated_treasure = ev
                    .block_ctx
                    .excavate_hand_birth
                    .filter(|(_, owner, _)| {
                        created_in_hand
                            && !ev.setup_phase
                            && !ev.identity_changed
                            && card_id.is_none()
                            && *owner == ev.controller
                    })
                    .and_then(|(actor, owner, tier)| {
                        let obtained = if tier == 0 {
                            self.highest_reachable_excavate_tier(owner)?
                        } else {
                            tier
                        };
                        let cards = self.excavate_rewards(owner, obtained);
                        (!cards.is_empty()).then_some((actor, cards))
                    });
                let hand_copy_pool = (created_in_hand && !ev.setup_phase && card_id.is_none())
                    .then(|| self.hand_copy_pool_at_birth(ev))
                    .flatten();
                let runic_discovery = (created_in_hand && !ev.setup_phase && card_id.is_none())
                    .then(|| self.runic_discovery_at_birth(ev))
                    .flatten();
                let (coin_birth, aya_coin) =
                    (created_in_hand && !ev.setup_phase && card_id.is_none())
                        .then(|| self.generated_coin_at_birth(ev))
                        .flatten()
                        .map_or((None, None), |(birth, replacement)| {
                            (Some(birth), replacement)
                        });
                let dark_gift_creator = ev.block_ctx.dark_gift_creator.as_ref().filter(|source| {
                    !ev.synthesized_snapshot
                        && !ev.block_ctx.in_game_reset
                        && !ev.identity_changed
                        && (source.card_id == "EDR_882"
                            || ((created_in_hand || ev.from == "DECK")
                                && self
                                    .shared_creator_rule(&source.card_id, ev.entity_id)
                                    .is_some()))
                });
                let dark_gift_proxy = dark_gift_creator
                    .and(ev.block_ctx.dark_gift_hand_proxy)
                    .map(|entity| entity.get());
                let exact_hand_birth = matches!(
                    ev.block_ctx.public_hand_effect,
                    Some(
                        crate::card_id::PublicHandEffect::SizedCopy { .. }
                            | crate::card_id::PublicHandEffect::Fixed
                            | crate::card_id::PublicHandEffect::DefeatedMinionCopy
                    )
                );
                let creator_pool_actor = (created_in_hand
                    && !ev.setup_phase
                    && (card_id.is_none()
                        || ev.block_ctx.player_effect_parent.is_some()
                        || exact_hand_birth))
                    .then(|| {
                        let (displayed_source, controller) = if let Some(source) = dark_gift_creator
                        {
                            (dark_gift_proxy.map(|_| source.entity_id), source.controller)
                        } else if ev.creator_card_id.is_some()
                            && ev.block_ctx.creator_controller > 0
                        {
                            let source = ev
                                .block_ctx
                                .hidden_hand_pool_source
                                .map(|(source, _)| source)
                                .filter(|source| {
                                    Some(*source)
                                        == ev.block_ctx.creator_entity_id.map(|id| id.get())
                                        && (ev.block_ctx.hidden_hand_pool_source_card_id.as_deref()
                                            == ev.creator_card_id
                                            || ev.block_ctx.hidden_hand_pool_is_sub_option)
                                });
                            (source, ev.block_ctx.creator_controller)
                        } else {
                            let (source, controller) = ev.block_ctx.hidden_hand_pool_source?;
                            (Some(source), controller)
                        };
                        let side = if controller == self.cs.my_player_id && controller > 0 {
                            MatchSide::Me
                        } else if controller == ev.controller && controller > 0 {
                            MatchSide::Opp
                        } else {
                            return None;
                        };
                        let opposing_controller = if side == MatchSide::Me {
                            ev.controller
                        } else {
                            self.cs.my_player_id
                        };
                        let opponent_class = self.current_pool_hero_class(opposing_controller);
                        let opponent_class_changed = self
                            .class_of_player(opposing_controller)
                            .is_some_and(|initial| Some(&initial) != opponent_class.as_ref());
                        use crate::tracker::session::CreatorPoolAction;
                        let action = displayed_source
                            .filter(|_| {
                                !ev.synthesized_snapshot
                                    && !ev.identity_changed
                                    && !ev.block_ctx.in_game_reset
                            })
                            .and_then(|_| {
                                let block = ev.block_ctx;
                                block
                                    .location_activation
                                    .clone()
                                    .map(CreatorPoolAction::Location)
                                    .or_else(|| {
                                        block.related_pool_play_seq.map(CreatorPoolAction::Play)
                                    })
                                    .or_else(|| {
                                        block
                                            .related_pool_trigger_seq
                                            .map(CreatorPoolAction::Trigger)
                                    })
                            });
                        let displayed_source_card_id = displayed_source
                            .and_then(|_| ev.block_ctx.hidden_hand_pool_source_card_id.clone());
                        if displayed_source_card_id
                            .as_deref()
                            .or(ev.creator_card_id)
                            .is_some_and(|id| {
                                crate::card_id::is_soot_spewer(id)
                                    && !matches!((displayed_source, action.as_ref()),
                                        (Some(entity), Some(CreatorPoolAction::Play(seq)))
                                            if self.active_soot_spewer_play(id, entity, controller, *seq))
                            })
                        {
                            return None;
                        }
                        if displayed_source_card_id
                            .as_deref()
                            .is_some_and(crate::card_id::discovers_at_resolved_cost)
                            && ev.block_ctx.cost_bound_discover.is_none()
                        {
                            return None;
                        }
                        if displayed_source_card_id
                            .as_deref()
                            .or(ev.creator_card_id)
                            .map(crate::card_id::strip_set_prefix)
                            == Some(crate::card_id::BLOODSCALP_STRATEGIST)
                            && (!matches!(action, Some(CreatorPoolAction::Play(_)))
                                || self.weapon_slot(controller).flatten().is_none())
                        {
                            return None;
                        }
                        let birth_creator = if action.is_some() {
                            displayed_source_card_id.as_deref().or(ev.creator_card_id)
                        } else if ev.creator_card_id.is_some()
                            && ev.block_ctx.creator_controller > 0
                            && !ev.synthesized_snapshot
                            && !ev.identity_changed
                            && !ev.block_ctx.in_game_reset
                        {
                            ev.creator_card_id
                        } else {
                            None
                        };
                        let deck_candidates =
                            birth_creator.and_then(|id| self.birth_pool_snapshot(id, side));
                        let opponent_deck_spells_at_birth = (action.is_some()
                            && displayed_source_card_id
                                .as_deref()
                                .map(crate::card_id::strip_set_prefix)
                                == Some(crate::card_id::HIPSTER))
                        .then(|| self.confirmed_opponent_deck_spells(side).into_boxed_slice());
                        Some(CreatorPoolActor {
                            side,
                            hero: self.generation_hero(controller),
                            opponent_class,
                            opponent_class_changed,
                            displayed_source,
                            displayed_source_card_id,
                            player_effect_play: ev.block_ctx.player_effect_parent.and_then(
                                |parent| {
                                    let play = self
                                        .cs
                                        .player_generation_effects
                                        .get(&displayed_source?)?;
                                    (parent == play.entity
                                        && matches!(action, Some(CreatorPoolAction::Trigger(_))))
                                    .then_some(*play)
                                },
                            ),
                            dark_gift_proxy,
                            creator_proxy: None,
                            deck_candidates,
                            opponent_deck_spells_at_birth,
                            confirmed_by_creator: dark_gift_proxy.is_none()
                                && ev.creator_card_id.is_some()
                                && ev.block_ctx.creator_controller > 0,
                            sands_of_time_rewound: action
                                .as_ref()
                                .and(ev.block_ctx.sands_of_time_rewound),
                            primus_ability: action.as_ref().and(ev.block_ctx.primus_ability),
                            action,
                            discover_cost: if ev.synthesized_snapshot || ev.identity_changed {
                                None
                            } else {
                                displayed_source
                                    .and(ev.block_ctx.cost_bound_discover)
                                    .and_then(|pick| pick.cost)
                            },
                            moon_blessing: ev.block_ctx.moon_blessing.map(|pick| {
                                crate::tracker::session::MoonBlessingBirth {
                                    source_entity: pick.source_entity,
                                    remaining_mana: pick.remaining_mana,
                                    imbue: self.cs.imbue.get(&controller).copied(),
                                }
                            }),
                            fools_gold_race: None,
                            emergency_meeting_product: None,
                            public_hand_birth: displayed_source
                                .filter(|source| {
                                    ev.block_ctx.block_source_entity == Some(*source)
                                        && !ev.block_ctx.in_game_reset
                                        && !ev.identity_changed
                                })
                                .and_then(|source| {
                                    let id = ev.block_ctx.draw_source_card_id.as_deref()?;
                                    let gallywix = ev.block_ctx.gallywix_result.as_deref();
                                    let mut target_dbf = gallywix
                                        .map(|birth| birth.card_id.as_str())
                                        .or(ev.block_ctx.amalgam_target.as_deref())
                                        .or(ev.block_ctx.defeated_minion_copy.as_deref())
                                        .and_then(|target| self.cards.get_by_alias(target))
                                        .map(|target| target.dbf_id);
                                    let effect = if matches!(
                                        ev.block_ctx.public_hand_effect,
                                        Some(crate::card_id::PublicHandEffect::Assembly { .. })
                                    ) {
                                        self.rules.assemble()?.rule(id)?;
                                        let selected_half = ev
                                            .block_ctx
                                            .assembly_donor
                                            .as_deref()
                                            .and_then(|donor| {
                                                target_dbf = Some(self.assembly_donor_dbf(donor)?);
                                                Some(donor.half)
                                            });
                                        crate::card_id::PublicHandEffect::Assembly { selected_half }
                                    } else if let Some(birth) = gallywix.filter(|_| {
                                        target_dbf.is_some()
                                            && crate::card_id::strip_set_prefix(id)
                                                == crate::card_id::GALLYWIX
                                    }) {
                                        crate::card_id::PublicHandEffect::Gallywix {
                                            copied_from: birth.copied_from,
                                        }
                                    } else if target_dbf.is_some()
                                        && crate::card_id::strip_set_prefix(id)
                                            == crate::card_id::AMALGAM_OF_THE_DEEP
                                    {
                                        crate::card_id::PublicHandEffect::AmalgamTribe
                                    } else {
                                        ev.block_ctx
                                            .public_hand_effect
                                            .or_else(|| crate::card_id::public_hand_effect(id))?
                                    };
                                    let generation_cost = match effect {
                                        crate::card_id::PublicHandEffect::JadeGuardians {
                                            unpublished_payments,
                                        } => {
                                            let paid =
                                                self.cs.history.two_mana.opp.saturating_add(
                                                    i64::from(unpublished_payments),
                                                );
                                            (!self.cs.play_timeline.has_gap() || paid >= 8)
                                                .then(|| 8 - paid.clamp(0, 8))
                                        }
                                        crate::card_id::PublicHandEffect::MerithraDiscount => {
                                            Some(1)
                                        }
                                        _ => None,
                                    };
                                    Some(crate::tracker::session::PublicHandBirth {
                                        pending_assembly_option: ev
                                            .block_ctx
                                            .assembly_option
                                            .filter(|_| {
                                                matches!(
                                                    effect,
                                                    crate::card_id::PublicHandEffect::Assembly {
                                                        selected_half: None
                                                    }
                                                )
                                            }),
                                        effect,
                                        generation_cost,
                                        target_dbf,
                                        script_value: self
                                            .cs
                                            .script_data_num1
                                            .get(&source)
                                            .copied(),
                                        health_payment_turn: (effect
                                            == crate::card_id::PublicHandEffect::OnyxiaMinion
                                            && self.cs.game.turn > 0)
                                            .then_some(self.cs.game.turn),
                                    })
                                }),
                        })
                    })
                    .flatten()
                    .or_else(|| self.dark_gift_redraw(ev, from_mine))
                    .or_else(|| self.generated_deck_origin(ev));
                let frozen_creator = creator_pool_actor
                    .as_ref()
                    .and_then(|actor| actor.displayed_source_card_id.as_deref())
                    .filter(|_| origin == OppHandOrigin::Drawn)
                    .map(str::to_owned);
                let mut pending_discount_source = None;
                let recovery = ev.hand_recovery();
                let creation_cost_delta = matches!(recovery, Some(HandRecovery::Godfrey { .. }))
                    .then_some(-1)
                    .or_else(|| {
                        if created_in_hand {
                            let creator = ev
                                .creator_card_id
                                .or_else(|| self.public_hand_creator(ev.entity_id));
                            let (creator, pending_source) = match creator {
                                Some(creator) => (creator, None),
                                None => (
                                    ev.block_ctx.draw_source_card_id.as_deref()?,
                                    Some(ev.block_ctx.block_source_entity?),
                                ),
                            };
                            let discount = match crate::card_id::strip_set_prefix(creator) {
                                "JAIL_875" => self
                                    .cs
                                    .hero_atk
                                    .get(&ev.controller)
                                    .copied()
                                    .filter(|attack| *attack > 0)?,
                                source => self.permanent_generation_discount(source)?,
                            };
                            pending_discount_source = pending_source;
                            Some(-discount)
                        } else if let Some(creator) = frozen_creator.as_deref() {
                            Some(-self.permanent_generation_discount(creator)?)
                        } else {
                            None
                        }
                    });
                let attack_pool_pick = (created_in_hand && !ev.block_ctx.in_game_reset)
                    .then(|| {
                        ev.block_ctx.attack_pool_pick.or_else(|| {
                            self.cs
                                .displayed_hand_creators
                                .get(&ev.entity_id)
                                .and_then(|source| self.attack_pool_pick(*source, ev.controller))
                        })
                    })
                    .flatten();
                let attack_pool_play_seq = attack_pool_pick
                    .filter(|pick| Some(*pick) == ev.block_ctx.attack_pool_pick)
                    .and(ev.block_ctx.related_pool_play_seq);
                let informant_class = created_in_hand
                    .then(|| {
                        let source = self.cs.displayed_hand_creators.get(&ev.entity_id)?;
                        self.displayed_informant_class(ev.entity_id, *source)
                    })
                    .flatten();
                let direct_draw = origin == OppHandOrigin::Drawn
                    && ev.from == "DECK"
                    && ev.from_controller.is_none()
                    && !ev.synthesized_snapshot
                    && !ev.identity_changed;
                let tutor_draw_cost_delta =
                    ev.block_ctx.tutor_draw_cost_delta.filter(|_| direct_draw);
                if tutor_draw_cost_delta.is_some() {
                    // 在牌库阶段读到的费用早于抽牌触发的价格变更。
                    self.cs.entity_cost.shift_remove(&ev.entity_id);
                }
                if direct_draw && self.cs.top_deck_zero_cost.opp > 0 {
                    self.cs.top_deck_zero_cost.opp -= 1;
                    self.cs.entity_cost.entry(ev.entity_id).or_insert(0);
                }
                self.cs.opp_hand.insert(
                    ev.entity_id,
                    OppHandRec {
                        entity_id: ev.entity_id,
                        alarashi_transform: None,
                        cost_transform: None,
                        transform_hero: None,
                        mirror_form: None,
                        imposter_form: None,
                        attack_pool_pick,
                        unchosen_options: None,
                        footsteps_carrier: None,
                        ivory_discovery: None,
                        trust_fall: None,
                        ascent: None,
                        generation_hero: if created_in_hand {
                            self.generation_hero(ev.controller)
                        } else {
                            Default::default()
                        },
                        attack_pool_play_seq,
                        scion_runes: 0,
                        creation_cost_delta,
                        pending_discount_source,
                        forged_in_hand: false,
                        health_payment_override: None,
                        recovered_card_id: match recovery {
                            // 对手高弗雷回收手牌绝不暴露精确卡面（仅保留 -1 费与燃烧池），对齐 Firestone `guessCardId: () => null`
                            Some(HandRecovery::Godfrey { .. }) => None,
                            _ => None,
                        },
                        confirmed_choice: None,
                        tea_set_twin: None,
                        ordered_draw: None,
                        played_draw_candidates: None,
                        tutor_draw_cost: ev.block_ctx.tutor_draw_cost.filter(|_| direct_draw),
                        tutor_draw_cost_delta,
                        icebelt_draw: None,
                        identified_by_bwonsamdi_boon: false,
                        arcanomicon_leyline: None,
                        informant_class,
                        creator_pool_actor,
                        generation_action: None,
                        hand_copy_pool,
                        excavated_treasure,
                        runic_discovery,
                        shatter: (created_in_hand && !ev.block_ctx.in_game_reset)
                            .then(|| ev.block_ctx.shatter.clone())
                            .flatten(),
                        reload_fully_reduced: false,
                        card_copy_links: Vec::new(),
                        copied_card_id: None,
                        dredged: false,
                        turn_end_discount_turn: None,
                        hand_reward_creator: ev.block_ctx.hand_reward_creator.as_ref().and_then(
                            |(creator_eid, dbf, current_card_id)| {
                                let orig = self.cards.get_by_dbf(*dbf)?.id.clone();
                                (!orig.is_empty() && orig != *current_card_id)
                                    .then_some((*creator_eid, orig))
                            },
                        ),
                        turn: if origin == OppHandOrigin::Start {
                            0
                        } else {
                            self.cs.game.turn
                        },
                        origin,
                        opening_coin,
                        aya_coin,
                        coin_birth,
                        card_id,
                        creator_card_id: dark_gift_creator
                            .map(|source| source.card_id.clone())
                            .or(frozen_creator)
                            .or_else(|| {
                                ev.block_ctx
                                    .hidden_hand_pool_is_sub_option
                                    .then(|| ev.block_ctx.hidden_hand_pool_source_card_id.clone())
                                    .flatten()
                            })
                            .or_else(|| {
                                let (creator_eid, dbf, current_card_id) =
                                    ev.block_ctx.hand_reward_creator.as_ref()?;
                                if ev.block_ctx.creator_entity_id.map(|id| id.get())
                                    == Some(*creator_eid)
                                {
                                    let orig = self.cards.get_by_dbf(*dbf)?.id.clone();
                                    (!orig.is_empty() && orig != *current_card_id).then_some(orig)
                                } else {
                                    None
                                }
                            })
                            .or_else(|| ev.creator_card_id.map(str::to_owned)),
                    },
                );
                self.remember_played_attack_pool(ev.entity_id);
                self.remember_played_hand_copy(ev.entity_id);
                self.remember_played_creator_pool(ev.entity_id);
                self.note_reload_repeat(
                    ev.entity_id,
                    ev.block_ctx
                        .creator_entity_id
                        .map(|id| id.get())
                        .or(ev.block_ctx.block_source_entity),
                );
                self.note_rightmost_hand_copy_birth(ev);
                self.note_card_copy_links_at_birth(ev);
                self.note_hogdriver_draw_entry(ev);
            }
            self.adopt_hand_buffs(ev.entity_id);
        }
    }
}
