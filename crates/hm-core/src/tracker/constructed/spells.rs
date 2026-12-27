//! 法术与出牌统计：法术施放记录与结算、持有法术、职业 / 元素 / 龙出牌计数、神谕。

use super::*;

impl Tracker {
    /// 记录龙牌打出。
    pub(super) fn note_dragon_played(&mut self, card_id: &str, mine: bool) {
        let is_dragon = self
            .cards
            .get_by_alias(card_id)
            .is_some_and(|c| c.has_race("DRAGON"));
        if !is_dragon {
            return;
        }
        if mine {
            self.cs.history.dragons_played.mine += 1;
        } else {
            self.cs.history.dragons_played.opp += 1;
        }
    }

    /// 计算法术的实际法力支出。
    pub(super) fn spell_mana_spent(&self, entity_id: i64, card_cost: Option<i64>) -> i64 {
        let cost = self
            .cs
            .entity_cost
            .get(&entity_id)
            .copied()
            .or(card_cost)
            .unwrap_or(0);
        cost.max(0)
    }

    /// 记录出牌职业。
    pub(super) fn note_class_played(&mut self, card_id: &str, mine: bool) {
        let pid = if mine {
            self.cs.my_player_id
        } else {
            self.resolve_opp_pid(None)
        };
        let klass = self.class_of_player(pid);
        let Some(klass) = klass else { return };
        let Some(card) = self.cards.get_by_alias(card_id) else {
            return;
        };
        let want = klass.to_uppercase();
        let mut classes: Vec<String> = Vec::new();
        if let Some(c) = &card.card_class {
            classes.push(c.to_uppercase());
        }
        if let Some(cs) = &card.classes {
            classes.extend(cs.iter().map(|c| c.to_uppercase()));
        }
        let hit = classes
            .iter()
            .any(|c| !c.is_empty() && c != "NEUTRAL" && *c == want);
        if !hit {
            return;
        }
        if mine {
            self.cs.history.class_played.mine += 1;
        } else {
            self.cs.history.class_played.opp += 1;
        }
    }

    /// Elementals are counted on play; successful spells settle separately.
    pub(super) fn note_elemental_play(
        &mut self,
        card_id: &str,
        card: Option<&crate::cards_db::CardData>,
        card_type: Option<&str>,
        mine: bool,
    ) {
        if card_type == Some("MINION") && card_is_elemental(card) {
            if mine {
                self.cs.elementals_this_turn.mine += 1;
                if !card_id.is_empty() {
                    *self
                        .cs
                        .elemental_cards_this_turn
                        .mine
                        .entry(card_id.to_owned())
                        .or_insert(0) += 1;
                }
            } else {
                self.cs.elementals_this_turn.opp += 1;
                if !card_id.is_empty() {
                    *self
                        .cs
                        .elemental_cards_this_turn
                        .opp
                        .entry(card_id.to_owned())
                        .or_insert(0) += 1;
                }
            }
        }
    }

    pub(super) fn spell_observation(&self, ev: &ZoneEv<'_>) -> PlayTargetObservation {
        // Constructed cast history waits for the whole PLAY to close. Real BG
        // logs (e.g. 139963) can omit the outer PLAY's BLOCK_END, so preserve
        // BG's event-time COUNTER handling instead of leaving tavern spells
        // permanently unconfirmed.
        if self.bg.bg_mode {
            return PlayTargetObservation::completed(self.cs.countered.contains(&ev.entity_id));
        }
        ev.block_ctx.play_target.clone()
    }

    pub(super) fn record_spell_cast(
        &mut self,
        ev: &ZoneEv<'_>,
        mine: bool,
        card: Option<&crate::cards_db::CardData>,
        observation: PlayTargetObservation,
    ) {
        let effective_cost = self.spell_mana_spent(ev.entity_id, card.map(|c| c.cost));
        let mana = ev.being_played.then_some(effective_cost);
        let alt_paid = self
            .cs
            .entity_alternate_cost
            .get(&ev.entity_id)
            .copied()
            .unwrap_or(0)
            > 0;
        let observed_payment = ev.block_ctx.play_payment;
        if ev.being_played {
            if let Some(school) = card.and_then(|spell| spell.spell_school.as_deref()) {
                self.record_held_school(ev.entity_id, mine, school, ev.card_id);
            }
        }
        let unconfirmed = if mine {
            &mut self.cs.history.unconfirmed_spells.mine
        } else {
            &mut self.cs.history.unconfirmed_spells.opp
        };
        let count = unconfirmed.entry(ev.card_id.to_owned()).or_default();
        *count = count.saturating_add(1);
        if mine && ev.being_played {
            self.record_held_spell(ev, observation.clone());
        }
        if self.cs.history.pending_spell_casts.len() >= MAX_PENDING_CASTS {
            // Missing BLOCK_END must not become a successful cast merely to
            // enforce the bound. Its unconfirmed aggregate remains excluded.
            self.cs.history.pending_spell_casts.remove(0);
            self.cs.play_timeline.mark_history_gap();
        }
        let bashana_parent = if ev.being_played {
            let creator_eid = ev
                .block_ctx
                .creator_entity_id
                .map(|id| id.get())
                .or_else(|| self.cs.entity_creator_id.get(&ev.entity_id).copied());
            creator_eid.and_then(|cid| {
                self.cs
                    .history
                    .bashana_treant_parent
                    .get(&cid)
                    .copied()
                    .or_else(|| {
                        self.cs
                            .history
                            .bashana_batches
                            .contains_key(&cid)
                            .then_some(cid)
                    })
            })
        } else {
            None
        };
        let from_bashana = ev.being_played
            && (bashana_parent.is_some() || {
                let creator = ev
                    .creator_card_id
                    .or_else(|| {
                        if mine {
                            self.cs
                                .history
                                .my_hand_creator
                                .get(&ev.entity_id)
                                .map(String::as_str)
                        } else {
                            self.cs
                                .opp_hand
                                .get(&ev.entity_id)
                                .and_then(|r| r.creator_card_id.as_deref())
                        }
                    })
                    .unwrap_or_default();
                !creator.is_empty()
                    && (self.rules.counter_table_contains(
                        crate::tracker::rules_api::CounterTable::BashanaTreantIds,
                        creator,
                    ) || self.rules.counter_table_contains(
                        crate::tracker::rules_api::CounterTable::BashanaIds,
                        creator,
                    ))
            });
        self.cs.history.pending_spell_casts.push(PendingSpellCast {
            entity_id: ev.entity_id,
            card_id: ev.card_id.to_owned(),
            mine,
            turn: self.cs.game.turn,
            mana,
            effective_cost,
            alt_paid,
            observed_payment,
            school: card.and_then(|c| c.spell_school.clone()),
            from_bashana,
            bashana_parent,
            observation,
        });
        self.settle_spell_casts();
    }

    /// Resolve only this PLAY's successful-spell contributions. Card-play
    /// history, deck/hand movements and unrelated effects are never rolled back.
    pub(super) fn record_non_spell_play(
        &mut self,
        ev: &ZoneEv<'_>,
        mine: bool,
        card_type: Option<&str>,
        observation: PlayTargetObservation,
    ) {
        if matches!(observation.resolution(), PlayResolution::Pending)
            && self.cs.game.turn > 0
            && !self.bg.bg_mode
        {
            if self.cs.pending_non_spell_plays.len() >= MAX_PENDING_CASTS {
                self.cs.pending_non_spell_plays.remove(0);
                self.cs.play_timeline.mark_history_gap();
            }
            self.cs
                .pending_non_spell_plays
                .push(super::super::session::PendingNonSpellPlay {
                    entity_id: ev.entity_id,
                    card_id: ev.card_id.to_owned(),
                    card_type: card_type.map(str::to_owned),
                    mine,
                    being_played: ev.being_played,
                    turn: self.cs.game.turn,
                    first_play_zone_seq: ev.block_ctx.first_play_zone_seq,
                    observation,
                });
            self.settle_non_spell_plays();
            return;
        }
        self.apply_non_spell_play_settlement(
            ev.entity_id,
            ev.card_id,
            card_type,
            mine,
            ev.being_played,
            ev.block_ctx.first_play_zone_seq,
            observation.countered(),
        );
    }

    fn settle_non_spell_plays(&mut self) {
        for play in std::mem::take(&mut self.cs.pending_non_spell_plays) {
            match play.observation.resolution() {
                PlayResolution::Sealed { countered, .. } => {
                    self.apply_non_spell_play_settlement(
                        play.entity_id,
                        &play.card_id,
                        play.card_type.as_deref(),
                        play.mine,
                        play.being_played,
                        play.first_play_zone_seq,
                        countered,
                    );
                }
                PlayResolution::Pending if play.turn == self.cs.game.turn => {
                    self.cs.pending_non_spell_plays.push(play);
                }
                PlayResolution::Pending | PlayResolution::Abandoned => {
                    self.cs.play_timeline.mark_history_gap();
                }
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "非法术打出结算汇集实体、卡种、阵营与反制/移区见证标量"
    )]
    fn apply_non_spell_play_settlement(
        &mut self,
        entity_id: i64,
        card_id: &str,
        card_type: Option<&str>,
        mine: bool,
        being_played: bool,
        first_play_zone_seq: Option<NonZeroI64>,
        obs_countered: bool,
    ) {
        let countered = if obs_countered {
            let map = if mine {
                &mut self.cs.history.countered_played.mine
            } else {
                &mut self.cs.history.countered_played.opp
            };
            *map.entry(card_id.to_owned()).or_insert(0) += 1;
            true
        } else {
            self.note_countered_play(entity_id, card_id, mine)
        };
        if countered {
            return;
        }
        let side = if mine { MatchSide::Me } else { MatchSide::Opp };
        if self.rules.deck_taint_on_play(card_id) {
            self.note_deck_replacement(side, card_id);
        }
        if !mine && being_played && strip_set_prefix(card_id) == crate::card_id::CHATTY_MACAW {
            if let Some((seq, spell)) = first_play_zone_seq.and_then(|seq| {
                let pool = self.dynamic_related_for(card_id, MatchSide::Opp, None)?;
                let spell = pool.cards.into_iter().next()?.card_id;
                Some((seq, spell))
            }) {
                self.cs
                    .history
                    .opp_play_pools
                    .insert((entity_id, seq), PlayedPoolEvidence::EnemySpell(spell));
            }
        }
        if being_played {
            let card = self.cards.get_by_alias(card_id).cloned();
            let is_minion = card_type.is_some_and(|t| t.eq_ignore_ascii_case("MINION"))
                || card
                    .as_ref()
                    .and_then(|c| c.card_type.as_deref())
                    .is_some_and(|t| t.eq_ignore_ascii_case("MINION"));
            if is_minion
                && !self.bg.bg_mode
                && card.as_ref().is_some_and(|c| c.has_mechanic("BATTLECRY"))
                && !card_id.is_empty()
            {
                let slot = if mine {
                    &mut self.cs.first_battlecry_this_turn.mine
                } else {
                    &mut self.cs.first_battlecry_this_turn.opp
                };
                if slot.is_none() {
                    *slot = Some(card_id.to_owned());
                }
            }
            self.note_played_global_effect(mine, card_id);
            self.note_elemental_play(card_id, card.as_ref(), card_type, mine);
            self.note_once_per_game_play(side, card_id);
            if mine {
                let mechanics = card.as_ref().and_then(|c| c.mechanics.clone());
                self.note_oracle_play(card_id, mechanics.as_deref());
            }
        }
    }

    pub(super) fn note_played_global_effect(&mut self, mine: bool, card_id: &str) {
        if self.bg.bg_mode || card_id.is_empty() {
            return;
        }
        let Some(rule) = self.rules.played_global_effect_of(card_id) else {
            return;
        };
        let controller = if mine {
            self.cs.my_player_id
        } else {
            self.resolve_opp_pid(None)
        };
        if controller <= 0 {
            return;
        }
        let base = strip_set_prefix(card_id).to_owned();
        if rule.unique
            && self
                .cs
                .history
                .global_card_effects
                .iter()
                .any(|(c, id)| *c == controller && id == &base)
        {
            return;
        }
        self.cs.history.global_card_effects.push((controller, base));
    }

    pub(in crate::tracker) fn settle_spell_casts(&mut self) {
        self.settle_uldir_plays();
        self.settle_non_spell_plays();
        for play in std::mem::take(&mut self.cs.history.pending_spell_casts) {
            match play.observation.resolution() {
                PlayResolution::Sealed { .. } => {}
                // A PLAY never outlives its turn.
                PlayResolution::Pending if play.turn == self.cs.game.turn => {
                    self.cs.history.pending_spell_casts.push(play);
                    continue;
                }
                // The outcome is lost: the cast stays in the unconfirmed
                // aggregate as unknown.
                PlayResolution::Pending | PlayResolution::Abandoned => {
                    self.cs.play_timeline.mark_history_gap();
                    continue;
                }
            }
            let unconfirmed = if play.mine {
                &mut self.cs.history.unconfirmed_spells.mine
            } else {
                &mut self.cs.history.unconfirmed_spells.opp
            };
            if let Some(count) = unconfirmed.get_mut(&play.card_id) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    unconfirmed.shift_remove(&play.card_id);
                }
            }
            if play.observation.countered() {
                let counts = if play.mine {
                    &mut self.cs.history.countered_played.mine
                } else {
                    &mut self.cs.history.countered_played.opp
                };
                let count = counts.entry(play.card_id).or_default();
                *count = count.saturating_add(1);
                continue;
            }
            let side = if play.mine {
                MatchSide::Me
            } else {
                MatchSide::Opp
            };
            self.note_once_per_game_cast(side, &play.card_id);
            self.note_played_global_effect(play.mine, &play.card_id);
            if self.rules.deck_taint_on_play(&play.card_id) {
                self.note_deck_replacement(side, &play.card_id);
            }
            let dmg = play.observation.damage_dealt();
            if dmg > 0 && play.turn == self.cs.game.turn {
                let slot = if play.mine {
                    &mut self.cs.spell_damage_this_turn.mine
                } else {
                    &mut self.cs.spell_damage_this_turn.opp
                };
                *slot = slot.saturating_add(dmg);
            }
            if play.effective_cost >= 5 {
                let (cnt, map) = if play.mine {
                    (
                        &mut self.cs.history.big_spells_cast.mine,
                        &mut self.cs.history.big_spell_cards.mine,
                    )
                } else {
                    (
                        &mut self.cs.history.big_spells_cast.opp,
                        &mut self.cs.history.big_spell_cards.opp,
                    )
                };
                *cnt = cnt.saturating_add(1);
                *map.entry(play.card_id.clone()).or_insert(0) += 1;
            }
            if let Some(fallback_mana) = play.mana {
                let spent = play
                    .observation
                    .mana_spent()
                    .or(play.observed_payment)
                    .map(|n| n.max(0))
                    .unwrap_or_else(|| if play.alt_paid { 0 } else { fallback_mana });
                let total = if play.mine {
                    &mut self.cs.history.spell_mana.mine
                } else {
                    &mut self.cs.history.spell_mana.opp
                };
                *total = total.saturating_add(spent);
                if play
                    .school
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("HOLY"))
                {
                    let holy_mana = if play.mine {
                        &mut self.cs.history.holy_spell_mana.mine
                    } else {
                        &mut self.cs.history.holy_spell_mana.opp
                    };
                    *holy_mana = holy_mana.saturating_add(spent);
                }
                if play.from_bashana {
                    let b_cost = self
                        .cards
                        .get_by_alias(&play.card_id)
                        .map_or(fallback_mana, |c| c.cost.max(0));
                    let bashana = if play.mine {
                        &mut self.cs.history.bashana_mana_used.mine
                    } else {
                        &mut self.cs.history.bashana_mana_used.opp
                    };
                    *bashana = bashana.saturating_add(b_cost);
                    if let Some(bid) = play.bashana_parent {
                        if let Some(batch) = self.cs.history.bashana_batches.get_mut(&bid) {
                            batch.mana_used = batch.mana_used.saturating_add(b_cost);
                        }
                    }
                }
                let completed = if play.mine {
                    self.turn_history.my_completed
                } else {
                    self.turn_history.opp_completed
                };
                let count = if play.turn == self.cs.game.turn {
                    Some(if play.mine {
                        &mut self.cs.spells_this_turn.mine
                    } else {
                        &mut self.cs.spells_this_turn.opp
                    })
                } else if completed == Some(play.turn) {
                    Some(if play.mine {
                        &mut self.cs.spells_last_turn.mine
                    } else {
                        &mut self.cs.spells_last_turn.opp
                    })
                } else {
                    None
                };
                if let Some(count) = count {
                    *count = count.saturating_add(1);
                }
            }
            if let Some(school) = play.school {
                if school.eq_ignore_ascii_case("NATURE") && play.turn == self.cs.game.turn {
                    let nat = if play.mine {
                        &mut self.cs.nature_spells_this_turn.mine
                    } else {
                        &mut self.cs.nature_spells_this_turn.opp
                    };
                    *nat = nat.saturating_add(1);
                }
                let schools = if play.mine {
                    &mut self.cs.history.spell_schools.mine
                } else {
                    &mut self.cs.history.spell_schools.opp
                };
                let count = schools.entry(school).or_default();
                *count = count.saturating_add(1);
            }
        }
        for record in self.cs.held_spell_casts.values_mut() {
            record.settle(self.rules.held_oracle_cap(&record.card_id));
        }
    }

    fn record_held_spell(&mut self, ev: &ZoneEv<'_>, observation: PlayTargetObservation) {
        let hand_entries = ev
            .block_ctx
            .hand_entries_during_play
            .as_deref()
            .unwrap_or_default();
        for (eid, record) in &mut self.cs.held_spell_casts {
            if !self.cs.my_hand.contains_key(eid) || hand_entries.contains(eid) {
                continue;
            }
            let cap = self.rules.held_oracle_cap(&record.card_id);
            if cap.is_some_and(|c| record.spells.len() >= c) {
                continue;
            }
            if record.pending.len() >= MAX_PENDING_CASTS {
                record.incomplete = true;
            } else if !record.incomplete {
                record.pending.push(HeldSpellCast {
                    card_id: ev.card_id.to_owned(),
                    observation: observation.clone(),
                });
            }
            record.settle(cap);
        }
    }

    /// 建立或更新实体的持有期法术记录。
    pub(super) fn touch_held_oracle(&mut self, entity_id: i64, card_id: &str, reset_spells: bool) {
        let has_rec = self.cs.held_spell_casts.contains_key(&entity_id);
        // synthesized FULL_ENTITY 可先以匿名 CREATED→HAND 到达
        if card_id.is_empty()
            && reset_spells
            && self.cs.reconnect_held_replay.contains(&entity_id)
            && has_rec
        {
            return;
        }
        if self.rules.oracle_of(card_id) != Some(hm_contract::types::OracleKind::Held3) {
            self.cs.reconnect_held_replay.shift_remove(&entity_id);
            self.cs.held_spell_casts.shift_remove(&entity_id);
            return;
        }
        let rec_card_id = self
            .cs
            .held_spell_casts
            .get(&entity_id)
            .map(|r| r.card_id.clone());
        let replaying_same_held_entity = reset_spells
            && self.cs.reconnect_held_replay.shift_remove(&entity_id)
            && rec_card_id.as_deref() == Some(card_id);
        if !reset_spells && has_rec && self.cs.reconnect_held_replay.contains(&entity_id) {
            // 匿名重放已由 SHOW 确认身份
            self.cs.reconnect_held_replay.shift_remove(&entity_id);
            if rec_card_id.as_deref() != Some(card_id) {
                self.cs.held_spell_casts.insert(
                    entity_id,
                    HeldSpellCasts {
                        card_id: card_id.to_string(),
                        spells: Vec::new(),
                        ..Default::default()
                    },
                );
                return;
            }
        }
        if !has_rec || (reset_spells && !replaying_same_held_entity) {
            self.cs.held_spell_casts.insert(
                entity_id,
                HeldSpellCasts {
                    card_id: card_id.to_string(),
                    spells: Vec::new(),
                    ..Default::default()
                },
            );
        } else if let Some(rec) = self.cs.held_spell_casts.get_mut(&entity_id) {
            rec.card_id = card_id.to_string();
        }
    }

    /// 为我方成功打出且未被反制的非法术牌记录 Oracle；法术不走这里，
    /// 调用方按类型分流，持有期记录由 `record_spell_cast` 按真实封口观测记，不在这里当作已成功。
    pub(super) fn note_oracle_play(&mut self, card_id: &str, mechanics: Option<&[String]>) {
        // 31.4.2 起摄影师与快照每局仅生效一次；拍快照的牌在 `oracles.json` 的 `fizzleSources`
        if self.rules.fizzle_source(card_id) && self.cs.fizzle_snapshot.is_none() {
            self.cs.fizzle_snapshot = Some(self.cs.my_hand.values().cloned().collect());
        }
        let has_battlecry = mechanics.is_some_and(|m| m.iter().any(|x| x == "BATTLECRY"));
        if has_battlecry
            && self.rules.oracle_of(card_id) != Some(hm_contract::types::OracleKind::Macaw)
        {
            self.cs.last_battlecry_card_id = Some(card_id.to_string());
        }
    }
}
