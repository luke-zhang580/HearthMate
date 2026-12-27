//! 选择：Choices / ChosenEntities（发现、留牌）、发现快照、牌库洗入与牌库效果边、CREATE_GAME 的待定结算。

use super::{lavagorger::IGNEOUS_LAVAGORGER, *};

const SPHERE_OF_SAPIENCE: &str = "SCH_259";
const A_NEW_FATE: &str = "SCH_259t";

impl PowerLogParser {
    pub(super) fn note_uluu_choice_tag(&mut self, parent: i64, tag: &str) {
        if self.card_id_str(parent) != crate::card_id::ULUU
            || self.tag_of(parent, "ZONE") != Some("HAND")
            || self.is_entity_definition(parent)
            || self.synthesized_snapshot_active
            || self.is_bg()
            || self.in_game_reset()
        {
            return;
        }
        let controller = self.controller_of(parent);
        if let Some(frame) = self.play_stack.last_mut().filter(|frame| {
            frame.block_type == BlockType::Trigger
                && frame.entity_id == parent
                && controller > 0
                && frame.actor_controller == controller
        }) {
            frame.card_mut().uluu_choice_tags |= 1 << u8::from(tag == "TAG_SCRIPT_DATA_NUM_2");
        }
    }

    pub(super) fn emit_uluu_choices(&mut self, frame: &PlayFrame) {
        if frame.card().uluu_choice_tags != 3 {
            return;
        }
        let parent = frame.entity_id;
        let controller = frame.actor_controller;
        let children =
            ["TAG_SCRIPT_DATA_NUM_1", "TAG_SCRIPT_DATA_NUM_2"].map(|tag| self.tag_int(parent, tag));
        if self.card_id_str(parent) != crate::card_id::ULUU
            || self.controller_of(parent) != controller
            || self.tag_of(parent, "ZONE") != Some("HAND")
            || self.tag_int(parent, "CHOOSE_ONE") != 1
            || children[0] == children[1]
            || !children.iter().all(|&child| {
                let creator = self.tag_int(child, "CREATOR");
                child > 0
                    && self.controller_of(child) == controller
                    && self.tag_of(child, "ZONE") == Some("SETASIDE")
                    && (creator == 0 || creator == parent)
                    && self.tag_int(child, "PARENT_CARD") == parent
                    && !self.card_id_str(child).is_empty()
            })
        {
            return;
        }
        self.emit(PowerEvent::UluuChoices {
            entity_id: parent,
            controller,
            cards: children.map(|child| self.card_id_str(child).to_owned()),
        });
    }

    pub(super) fn handle_local_mulligan_submit(&mut self, payload: &str) {
        if !self.mulligan_phase || self.is_bg() || self.spectating || self.local_player_id <= 0 {
            return;
        }
        let Some(choice_id) = payload
            .trim()
            .strip_prefix("id=")
            .and_then(|s| s.strip_suffix(" ChoiceType=MULLIGAN"))
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|id| *id > 0)
        else {
            return;
        };
        if self.mulligan_choice_by_player.get(&self.local_player_id) == Some(&choice_id) {
            self.emit(PowerEvent::PlayerTag {
                player_id: self.local_player_id,
                tag: "MULLIGAN_STATE".to_owned(),
                value: 1,
            });
        }
    }

    fn general_choice_player(&mut self, reference: &str) -> i64 {
        // 天梯对局可能已识别出本地玩家，但仍将对手打印为匿名玩家。
        if reference.trim() == UNKNOWN_PLAYER
            && self.local_player_id > 0
            && self.players.len() == 2
            && !self.is_bg()
            && !self.spectating
            && !self.catchup_guard
            && self
                .players
                .get(&self.local_player_id)
                .is_some_and(|p| p.name.is_some())
        {
            return self
                .claim_unnamed_opponent(UNKNOWN_PLAYER)
                .map_or(0, |(pid, _)| pid);
        }
        self.resolve_player_ref(reference)
    }

    pub(super) fn handle_entity_choices(&mut self, rest: &str) {
        if let Some(head) = RE_CHOICES_HEAD.captures(rest) {
            if let Some(card) = self.play_stack.last_mut().and_then(PlayFrame::card_opt_mut) {
                card.hand_choices.retain(|choice| choice.selected.is_some());
            }
            self.chosen_deck_effect = None;
            self.sphere_choice = None;
            self.chosen_aya = None;
            // 新 head 到达时不得 flush 重发旧快照（跨轮询批次会短暂显示上一轮选项）。
            // 有进行中的选择则先发清除，再开始积累新候选；单批次 head+候选路径不受影响。
            if let Some(prev) = self.pending_discover.take() {
                self.emit(PowerEvent::DiscoverEnd {
                    choice_id: Some(prev.id),
                    hidden_discover: None,
                });
            }
            let pid = if &head[3] == "GENERAL" {
                self.general_choice_player(&head[2])
            } else {
                self.resolve_player_ref(head[2].trim())
            };
            let id = js_parse_int(&head[1]).unwrap_or(0);
            if &head[3] == "MULLIGAN" && pid > 0 && id > 0 {
                self.mulligan_choice_by_player.insert(pid, id);
            }
            self.pending_discover = Some(PendingDiscover {
                id,
                player_id: if pid != 0 { Some(pid) } else { None },
                choice_type: head[3].to_owned(),
                source_card_id: None,
                source_entity_id: None,
                cards: Vec::new(),
                ..PendingDiscover::default()
            });
            return;
        }
        if self.pending_discover.is_none() {
            return;
        }
        if let Some(src) = RE_CHOICES_SOURCE.captures(rest) {
            let raw_ref = &src[1];
            let entity = self.resolve_ref(raw_ref);
            let card_m = RE_REF_BRACKET_CARD
                .captures(raw_ref)
                .map(|c| c[1].to_owned())
                .filter(|c| !c.is_empty());
            let entity_card = entity
                .map(|id| self.card_id_of(id))
                .filter(|c| !c.is_empty());
            let deck_effect_play = entity
                .filter(|&id| {
                    self.pending_discover.as_ref().and_then(|d| d.player_id)
                        == Some(self.controller_of(id))
                })
                .filter(|&id| {
                    matches!(
                        self.card_id_str(id),
                        "TLC_514" | "EDR_102t" | "CAP_403" | "DEEP_999t3"
                    )
                })
                .filter(|&id| {
                    card_m
                        .as_deref()
                        .is_none_or(|shown| shown == self.card_id_str(id))
                })
                .and_then(|id| {
                    if self.card_id_str(id) == "EDR_102t" {
                        self.jump_scare_choice(id).map(|(_, seq)| seq)
                    } else {
                        self.direct_deck_effect_play(id, self.card_id_str(id))
                    }
                });
            let hand_choice_frame = self
                .play_stack
                .last()
                .filter(|f| {
                    Some(f.entity_id) == entity
                        && matches!(f.block_type, BlockType::Power | BlockType::Trigger)
                })
                .filter(|_| {
                    !self.is_bg() && !self.synthesized_snapshot_active && !self.in_game_reset()
                })
                .filter(|_| {
                    card_m
                        .as_ref()
                        .zip(entity_card.as_ref())
                        .is_none_or(|(a, b)| a == b)
                })
                .map(|f| f.seq);
            if let Some(d) = self.pending_discover.as_mut() {
                d.hand_choice_frame = hand_choice_frame;
                if let Some(id) = entity {
                    d.source_entity_id = Some(id);
                }
                if let Some(c) = card_m {
                    d.source_card_id = Some(c);
                } else if let Some(c) = entity_card {
                    d.source_card_id = Some(c);
                }
                d.deck_effect_play = deck_effect_play;
            }
            return;
        }
        if let Some(ent) = RE_CHOICES_ENTITY.captures(rest) {
            let raw_ref = &ent[2];
            let entity = self.resolve_ref(raw_ref);
            let card_m = RE_REF_BRACKET_CARD
                .captures(raw_ref)
                .map(|c| c[1].to_owned())
                .filter(|c| {
                    !c.is_empty()
                        && !entity.is_some_and(|id| self.is_discarded_rewind_identity(id, c))
                });
            let card_id = card_m
                .or_else(|| {
                    entity
                        .map(|id| self.card_id_of(id))
                        .filter(|c| !c.is_empty())
                })
                .unwrap_or_default();
            let entity_id = entity.unwrap_or(0);
            if ent[1].parse::<usize>() == Ok(0) && entity_id > 0 {
                self.observe_first_discover_offer(entity_id);
            }
            if let Some(id) = self
                .pending_discover
                .as_ref()
                .filter(|d| {
                    !self.is_bg()
                        && d.choice_type == "MULLIGAN"
                        && d.player_id.is_none()
                        && d.id > 0
                })
                .map(|d| d.id)
            {
                let owner = self.controller_of(entity_id);
                let observed = self.unnamed_mulligan_owners.entry(id).or_insert(owner);
                if *observed != owner {
                    *observed = 0;
                }
            }
            if let Some(d) = self
                .pending_discover
                .as_mut()
                .filter(|d| d.choice_type == "GENERAL")
            {
                if ent[1].parse::<usize>().ok() != Some(d.option_entities.len()) || entity_id <= 0 {
                    d.hand_choice_frame = None;
                }
                d.option_entities.push(entity_id);
            }
            if entity_id != 0 && !card_id.is_empty() {
                if let Some(d) = self.pending_discover.as_mut() {
                    d.cards.push(DiscoverChoice {
                        entity_id,
                        card_id,
                        ..Default::default()
                    });
                }
            }
            self.emit_discover_snapshot();
        }
    }

    fn observe_first_discover_offer(&mut self, option: i64) {
        use crate::card_id::{
            deck_discover_copy_limit, discovers_into_hand_from_deck, strip_set_prefix,
            BENEVOLENT_BANKER, HARMONICA_SOLOIST, NAIELLE_TRACKING_POWER,
        };

        let Some(choice) = self.pending_discover.as_ref() else {
            return;
        };
        let Some(card_id) = choice.source_card_id.as_deref() else {
            return;
        };
        if (card_id != HARMONICA_SOLOIST
            && !discovers_into_hand_from_deck(card_id)
            && deck_discover_copy_limit(card_id).is_none())
            || choice.choice_type != "GENERAL"
            || !choice.option_entities.is_empty()
        {
            return;
        }
        let Some(effect) = self.play_stack.last() else {
            return;
        };
        let source = effect.entity_id;
        let controller = effect.actor_controller;
        if effect.block_type == BlockType::Power
            && Some(effect.seq) == choice.hand_choice_frame
            && Some(source) == choice.source_entity_id
            && (card_id != NAIELLE_TRACKING_POWER || effect.hero_power_effect)
            && source != option
            && controller > 0
            && (self.controller_of(option) <= 0 || self.controller_of(option) == controller)
            && Some(controller) == choice.player_id
        {
            if let Some(play_seq) = self.direct_deck_effect_play(source, card_id) {
                let event = if card_id == HARMONICA_SOLOIST {
                    PowerEvent::SoloistSecretOffered {
                        source,
                        controller,
                        play_seq,
                    }
                } else {
                    let enemy_deck_controller = if strip_set_prefix(card_id) == BENEVOLENT_BANKER {
                        let Some(owner) = self.deck_discover_option_owner(option, source) else {
                            return;
                        };
                        (owner != controller).then_some(owner)
                    } else {
                        None
                    };
                    PowerEvent::DeckDiscoverOffered {
                        source,
                        source_card_id: card_id.to_owned(),
                        controller,
                        play_seq,
                        enemy_deck_controller,
                    }
                };
                self.emit(event);
            }
        }
    }

    pub(super) fn handle_entities_chosen(&mut self, rest: &str) {
        if let Some(head) = RE_CHOSEN_HEAD.captures(rest) {
            let choice_id = js_parse_int(&head[1]).unwrap_or(0);
            let chosen_player = rest
                .split_once(" Player=")
                .and_then(|(_, after)| after.split_once(" EntitiesCount="));
            if let Some(pid) = self
                .unnamed_mulligan_owners
                .swap_remove(&choice_id)
                .filter(|id| *id > 0)
            {
                if let Some(name) = chosen_player
                    .map(|(name, _)| name.trim())
                    .filter(|name| {
                        name.rsplit_once('#').is_some_and(|(base, digits)| {
                            !base.is_empty()
                                && !digits.is_empty()
                                && digits.bytes().all(|c| c.is_ascii_digit())
                        })
                    })
                    .filter(|name| self.resolve_player_ref(name) == 0)
                {
                    if let Some(slot) = self
                        .players
                        .get_mut(&pid)
                        .filter(|slot| slot.name.is_none())
                    {
                        slot.name = Some(name.to_owned());
                        self.emit(PowerEvent::PlayerName {
                            player_id: pid,
                            name: name.to_owned(),
                        });
                    }
                }
            }
            let owner = chosen_player
                .filter(|(_, count)| count.trim() == "1")
                .map(|(name, _)| self.general_choice_player(name));
            self.begin_hand_choice(choice_id, owner);
            self.sphere_choice = None;
            self.chosen_deck_effect = self
                .pending_discover
                .as_ref()
                .filter(|d| {
                    d.id == choice_id
                        && d.choice_type == "GENERAL"
                        && matches!(
                            d.source_card_id.as_deref(),
                            Some(
                                "CAP_403"
                                    | "TLC_514"
                                    | "EDR_102t"
                                    | "DEEP_999t3"
                                    | IGNEOUS_LAVAGORGER
                                    | SPHERE_OF_SAPIENCE
                            )
                        )
                        && owner.is_some_and(|pid| pid > 0 && d.player_id == Some(pid))
                })
                .cloned();
            self.chosen_aya = self
                .pending_discover
                .as_ref()
                .filter(|d| {
                    d.id == choice_id
                        && d.choice_type.eq_ignore_ascii_case("GENERAL")
                        && d.player_id
                            .is_some_and(|pid| pid > 0 && pid == self.local_player_id)
                        && d.source_card_id
                            .as_deref()
                            .map(crate::card_id::strip_set_prefix)
                            == Some(crate::card_id::AYA)
                })
                .cloned();
            let hidden_discover = self
                .pending_discover
                .as_ref()
                .filter(|d| {
                    d.id == choice_id
                        && d.choice_type.eq_ignore_ascii_case("GENERAL")
                        && d.cards.is_empty()
                        && !d.option_entities.is_empty()
                        && !d.option_entities.iter().any(|&eid| {
                            matches!(self.card_id_str(eid), "TIME_000ta" | "TIME_000tb")
                        })
                })
                .and_then(|d| {
                    let pid = d.player_id.or(owner).filter(|&p| p > 0)?;
                    let src = d.source_card_id.clone().filter(|s| !s.is_empty())?;
                    Some((pid, src))
                });
            if self
                .pending_discover
                .as_ref()
                .is_some_and(|d| d.id == choice_id)
            {
                self.flush_discover();
            }
            self.emit(PowerEvent::DiscoverEnd {
                choice_id: Some(choice_id),
                hidden_discover,
            });
            return;
        }
        let Some(ent) = RE_CHOSEN_ENTITY.captures(rest) else {
            return;
        };
        let selected = self.resolve_ref(&ent[1]);
        if let Some(card) = self.play_stack.last_mut().and_then(PlayFrame::card_opt_mut) {
            if let Some(choice) = card
                .hand_choices
                .last_mut()
                .filter(|c| c.selected.is_none())
            {
                choice.selected = selected
                    .filter(|id| rest.contains("Entities[0]=") && choice.options.contains(id));
                if choice.selected.is_none() {
                    card.hand_choices.pop();
                }
            }
        }
        if let Some(choice) = self.chosen_aya.take() {
            let chosen = selected
                .and_then(|entity| choice.cards.iter().find(|card| card.entity_id == entity));
            if let (Some(card), Some(source), Some(controller)) =
                (chosen, choice.source_entity_id, choice.player_id)
            {
                if let Some(id) = crate::card_id::aya_coin_variant(&card.card_id) {
                    self.emit(PowerEvent::AyaCoinChoice {
                        source_entity_id: source,
                        controller,
                        card_id: id.to_owned(),
                    });
                }
            }
        } else if let Some(choice) = self.chosen_deck_effect.take() {
            if let Some(copy) = selected.filter(|id| choice.option_entities.contains(id)) {
                if choice.source_card_id.as_deref() == Some(IGNEOUS_LAVAGORGER) {
                    if rest.contains("Entities[0]=") {
                        self.begin_lavagorger_dredge(&choice, copy);
                    }
                    return;
                }
                if choice.source_card_id.as_deref() == Some(SPHERE_OF_SAPIENCE) {
                    if rest.contains("Entities[0]=") {
                        self.begin_sphere_choice(&choice, copy);
                    }
                    return;
                }
                if choice.source_card_id.as_deref() != Some("CAP_403") {
                    self.note_discover_products(choice, copy);
                    return;
                }
                let original = self.tag_int(copy, "LINKED_ENTITY");
                let owner = self.controller_of(original);
                if original > 0
                    && owner > 0
                    && choice.player_id.is_some_and(|pid| pid > 0 && pid != owner)
                    && self.tag_of(original, "ZONE") == Some("DECK")
                {
                    let face = self.card_id_str(copy);
                    let original_face = self.card_id_str(original);
                    if !face.is_empty() && !original_face.is_empty() && face != original_face {
                        return;
                    }
                    let card_id = if face.is_empty() { original_face } else { face }.to_owned();
                    if let (Some(play_seq), Some(source_entity_id), Some(controller)) = (
                        choice.deck_effect_play,
                        choice.source_entity_id,
                        choice.player_id,
                    ) {
                        if !card_id.is_empty() {
                            self.emit(PowerEvent::EnemyDeckEffectResult {
                                source_card_id: "CAP_403".into(),
                                controller,
                                source_entity_id,
                                play_seq,
                                entity_id: original,
                                card_id: card_id.clone(),
                                moved_to_top: true,
                            });
                        }
                    }
                    self.emit(PowerEvent::DeckEdge {
                        entity_id: original,
                        controller: owner,
                        card_id,
                        edge: hm_contract::types::DeckPositionNamed::Top,
                        observed_cost: None,
                        dredged: false,
                    });
                }
            }
        }
    }

    fn begin_sphere_choice(&mut self, choice: &PendingDiscover, selected: i64) {
        let (Some(weapon), Some(controller), [first, second]) = (
            choice.source_entity_id,
            choice.player_id,
            choice.option_entities.as_slice(),
        ) else {
            return;
        };
        if first == second
            || self.is_bg()
            || self.setup_phase
            || self.synthesized_snapshot_active
            || self.in_game_reset()
            || self.card_id_str(weapon) != SPHERE_OF_SAPIENCE
            || self.tag_of(weapon, "ZONE") != Some("PLAY")
            || self.controller_of(weapon) != controller
        {
            return;
        }
        self.sphere_choice = Some(PendingSphereChoice {
            weapon,
            controller,
            selected,
            inspected: if selected == *first { *second } else { *first },
            turn: self.last_turn,
        });
        self.resolve_sphere_choice(selected, false);
    }

    pub(super) fn resolve_sphere_choice(&mut self, id: i64, after_durability_loss: bool) {
        let Some(choice) = self.sphere_choice.filter(|choice| {
            if after_durability_loss {
                id == choice.weapon
            } else {
                [choice.selected, choice.inspected].contains(&id)
            }
        }) else {
            return;
        };
        let face = self.card_id_str(choice.selected);
        let creator = self.tag_int(choice.selected, "CREATOR");
        let controller = self.controller_of(choice.selected);
        if choice.turn != self.last_turn
            || self.synthesized_snapshot_active
            || self.in_game_reset()
            || (!face.is_empty() && face != A_NEW_FATE)
            || (creator > 0 && creator != choice.weapon)
            || (controller > 0 && controller != choice.controller)
            || self.card_id_str(choice.weapon) != SPHERE_OF_SAPIENCE
            || self.controller_of(choice.weapon) != choice.controller
        {
            self.sphere_choice = None;
            return;
        }
        if face != A_NEW_FATE || creator != choice.weapon || controller != choice.controller {
            return;
        }

        // 牌库关联属于被检视的备选项（常在所选衍生物之后揭示），衍生物本身绝不是牌库实体。
        let inspected = choice.inspected;
        let link = self.tag_int(inspected, "LINKED_ENTITY");
        let copied_from = self.tag_int(inspected, "COPIED_FROM_ENTITY_ID");
        let entity_id = (link > 0
            && self.controller_of(inspected) == controller
            && self.tag_int(inspected, "CREATOR") == choice.weapon
            && self.card_id_str(inspected) != A_NEW_FATE
            && matches!(
                self.tag_of(inspected, "ZONE"),
                Some("SETASIDE" | "GRAVEYARD")
            )
            && (copied_from == 0 || copied_from == link)
            && self.controller_of(link) == controller
            && self.tag_of(link, "ZONE") == Some("DECK"))
        .then_some(link);
        if entity_id.is_none() && !after_durability_loss {
            return;
        }
        let card_id = entity_id.map_or_else(String::new, |entity| {
            // R17.17-01：对手智慧之球若目标无 `REVEALED=1`，仅允许使用备选项自身公开揭示的卡面
            // (`inspected`)，严禁回退读取牌库实体缓存卡面（防明牌洗入/拼点已见牌泄露）。
            let opp_unrevealed = self.local_player_id > 0
                && choice.controller != self.local_player_id
                && self.tag_by_alias(entity, &["REVEALED", "410"]) != Some("1");
            if opp_unrevealed {
                return if copied_from == entity {
                    self.card_id_of(inspected)
                } else {
                    String::new()
                };
            }
            let card = self.card_id_str(entity);
            if card.is_empty() && copied_from == entity {
                self.card_id_of(inspected)
            } else {
                card.to_owned()
            }
        });
        self.sphere_choice = None;
        self.emit(PowerEvent::DeckTopToBottom {
            controller: choice.controller,
            entity_id,
            card_id,
        });
    }

    fn jump_scare_choice(&self, proxy: i64) -> Option<(i64, NonZeroI64)> {
        let source = self.tag_int(proxy, "DISPLAYED_CREATOR");
        let [.., play, power, inner] = self.play_stack.as_slice() else {
            return None;
        };
        if self.is_bg()
            || self.in_game_reset()
            || self.card_id_str(source) != "EDR_882"
            || self.card_id_str(proxy) != "EDR_102t"
            || self.tag_int(proxy, "CREATOR") != source
            || inner.entity_id != proxy
            || inner.block_type != BlockType::Power
            || play.entity_id != source
            || power.entity_id != source
            || play.block_type != BlockType::Play
            || power.block_type != BlockType::Power
            || play.actor_controller <= 0
            || play.actor_controller != power.actor_controller
            || play.actor_controller != inner.actor_controller
        {
            return None;
        }
        Some((source, NonZeroI64::new(play.seq)?))
    }

    fn begin_hand_choice(&mut self, choice_id: i64, owner: Option<i64>) {
        // 做出猜牌选择的玩家是该附魔拥有者的对手。
        let opponent_guess = self.pending_discover.as_ref().is_some_and(|choice| {
            choice.source_card_id.as_deref() == Some("REV_000e")
                && self.local_player_id > 0
                && self.play_stack.last().is_some_and(|frame| {
                    frame.block_type == BlockType::Trigger
                        && frame.actor_controller > 0
                        && owner.is_some_and(|pid| pid > 0 && pid != frame.actor_controller)
                })
                && !choice.option_entities.is_empty()
                && choice.option_entities.iter().all(|id| {
                    Some(self.controller_of(*id)) == owner
                        && self.tag_of(*id, "ZONE") == Some("SETASIDE")
                })
        });
        let assembly_target = self
            .play_stack
            .last()
            .and_then(|frame| {
                self.tag_by_alias(frame.entity_id, &["ASSEMBLE_TARGET", "4694"])?
                    .parse::<i64>()
                    .ok()
            })
            .filter(|id| *id > 0);
        let Some(frame) = self.play_stack.last_mut() else {
            return;
        };
        if let Some(card) = frame.card_opt_mut() {
            card.hand_choices.retain(|choice| choice.selected.is_some());
        }
        let Some(discover) = self.pending_discover.as_ref() else {
            return;
        };
        let Some(source_card) = &discover.source_card_id else {
            return;
        };
        let correct_owner = if source_card == "REV_000e" {
            opponent_guess
        } else {
            owner == Some(frame.actor_controller)
        };
        if frame.actor_controller <= 0
            || discover.hand_choice_frame != Some(frame.seq)
            || !correct_owner
            || owner != discover.player_id
            || discover.id != choice_id
            || discover.choice_type != "GENERAL"
            || discover.source_entity_id != Some(frame.entity_id)
            || !matches!(frame.block_type, BlockType::Trigger | BlockType::Power)
        {
            return;
        }
        let options = &discover.option_entities;
        // 合格候选池不足三张时发现选项可能少于三张；拼装选择组件同样采用四选一布局。
        if !opponent_guess
            && !(1..=3).contains(&options.len())
            && !(assembly_target.is_some() && options.len() == 4)
        {
            return;
        }
        if options
            .iter()
            .enumerate()
            .all(|(index, id)| !options[..index].contains(id))
        {
            frame.card_mut().hand_choices.push(HandChoice {
                source_card: source_card.clone(),
                options: options.clone(),
                assembly_target,
                selected: None,
                entered_hand: false,
                discount_enchantment: None,
            });
        }
    }

    pub(super) fn note_titan_spawn_birth(&mut self, entity: i64) {
        let Some(spell) = self.sub_spells.last() else {
            return;
        };
        let Some(frame) = self.play_stack.last() else {
            return;
        };
        if spell.source_entity_id != frame.entity_id
            || spell.depth != self.play_stack.len()
            || self.controller_of(entity) != frame.actor_controller
        {
            return;
        }
        let hand = match (spell.prefab.as_str(), self.tag_of(entity, "ZONE")) {
            (GIFT_OF_YSHAARJ_SPAWN_PLAY, Some("PLAY"))
                if self.tag_of(entity, "CARDTYPE") == Some("MINION") =>
            {
                false
            }
            (GIFT_OF_YSHAARJ_SPAWN_HAND, Some("HAND")) => true,
            _ => return,
        };
        if let Some(spawn) = self
            .play_stack
            .last_mut()
            .and_then(PlayFrame::card_opt_mut)
            .and_then(|c| c.titan_spawn.as_mut())
        {
            let slot = if hand {
                &mut spawn.hand
            } else {
                &mut spawn.minion
            };
            spawn.ambiguous |= slot.replace(entity).is_some();
        }
    }

    pub(super) fn emit_titan_spawn_copy(&mut self, frame: &PlayFrame) {
        let Some(spawn) = frame.card().titan_spawn.as_deref().filter(|s| !s.ambiguous) else {
            return;
        };
        let (Some(minion), Some(hand)) = (spawn.minion, spawn.hand) else {
            return;
        };
        let source = frame.entity_id;
        let controller = frame.actor_controller;
        let face = self.card_id_str(minion);
        let creator = self.tag_int(hand, "CREATOR");
        let displayed = self.tag_int(hand, "DISPLAYED_CREATOR");
        if face.is_empty()
            || (!self.card_id_str(hand).is_empty() && self.card_id_str(hand) != face)
            || self.card_id_str(source) != crate::card_id::YSHAARJ_TITAN_BANE
            || self.controller_of(source) != controller
            || self.controller_of(minion) != controller
            || self.controller_of(hand) != controller
            || self.tag_of(hand, "ZONE") != Some("HAND")
            || self.tag_int(minion, "CREATOR") != source
            || (creator != source && displayed != source)
            || (creator != 0 && creator != source)
            || (displayed != 0 && displayed != source)
            || [minion, hand].iter().any(|id| {
                self.entities
                    .get(id)
                    .is_none_or(|e| e.origin.identity_changed)
            })
        {
            return;
        }
        self.emit(PowerEvent::TitanSpawnCopy {
            hand,
            source,
            controller,
            card_id: face.to_owned(),
        });
    }

    pub(super) fn note_ivory_rook_armor(&mut self, hero: i64, old: Option<&str>, new: &str) {
        let Some(frame) = self.play_stack.last() else {
            return;
        };
        let source = frame.entity_id;
        let controller = frame.actor_controller;
        if self.card_id_str(source) != "WON_116"
            || !self.sub_spells.last().is_some_and(|spell| {
                spell.depth == self.play_stack.len() && spell.source_entity_id == source
            })
            || self.controller_of(hero) != controller
            || self.tag_of(hero, "CARDTYPE") != Some("HERO")
            || self
                .players
                .get(&controller)
                .is_none_or(|p| self.tag_int(p.entity_id, "HERO_ENTITY") != hero)
        {
            return;
        }
        let transition = old.and_then(strict_int).zip(strict_int(new));
        if transition.is_some_and(|(before, after)| before == after) {
            return;
        }
        if let Some(pick) = self
            .play_stack
            .last_mut()
            .and_then(PlayFrame::card_opt_mut)
            .and_then(|c| c.ivory_discovery.as_mut())
        {
            pick.ambiguous |= pick.armor.is_some();
            pick.armor = transition
                .filter(|&(before, after)| before >= 0 && after > before)
                .map(|(before, after)| (hero, before, after));
            pick.ambiguous |= pick.armor.is_none();
        }
    }

    pub(super) fn emit_ivory_discovery_cost(&mut self, frame: &PlayFrame) {
        let Some(pick) = frame
            .card()
            .ivory_discovery
            .as_deref()
            .filter(|v| !v.ambiguous && v.pending_amount.is_none())
        else {
            return;
        };
        let Some(hand) = pick.hand else { return };
        let source = frame.entity_id;
        let source_card = self.card_id_str(source);
        let (hero, amount, at_least) = if crate::card_id::is_ivory_knight(source_card) {
            let Some((hero, amount, before)) = pick.heal else {
                return;
            };
            let Some(after) = self.tag_of(hero, "DAMAGE").and_then(strict_int) else {
                return;
            };
            if after < 0 || before.checked_sub(after) != Some(amount) {
                return;
            }
            (hero, amount, after == 0)
        } else if source_card == "WON_116" {
            let Some((hero, before, after)) = pick.armor else {
                return;
            };
            if self.tag_of(hero, "ARMOR").and_then(strict_int) != Some(after) {
                return;
            }
            (hero, after - before, false)
        } else {
            return;
        };
        let controller = frame.actor_controller;
        let creator = self.tag_int(hand, "CREATOR");
        let displayed = self.tag_int(hand, "DISPLAYED_CREATOR");
        if self
            .players
            .get(&controller)
            .is_none_or(|p| self.tag_int(p.entity_id, "HERO_ENTITY") != hero)
            || self.controller_of(hand) != controller
            || self.controller_of(source) != controller
            || self.tag_of(hand, "ZONE") != Some("HAND")
            || self
                .entities
                .get(&hand)
                .is_none_or(|e| e.origin.identity_changed)
            || (creator != source && displayed != source)
            || (creator != 0 && creator != source)
            || (displayed != 0 && displayed != source)
        {
            return;
        }
        self.emit(PowerEvent::IvoryDiscoveryCost {
            hand,
            source,
            source_card: source_card.to_owned(),
            controller,
            amount,
            at_least,
        });
    }

    pub(super) fn resolve_follow_markers(&mut self, changed: i64) {
        use crate::card_id::{FOLLOW_PLAYER_ENCHANT, FOLLOW_THE_FOOTSTEPS_DBF};
        if self.is_bg() || self.synthesized_snapshot_active {
            return;
        }
        if self.card_id_str(changed) == FOLLOW_PLAYER_ENCHANT
            && self.tag_of(changed, "ZONE") == Some("PLAY")
            && matches!(
                self.tag_by_alias(changed, &["TAG_SCRIPT_DATA_NUM_2", "3"])
                    .and_then(strict_int)
                    .unwrap_or(0),
                0 | FOLLOW_THE_FOOTSTEPS_DBF
            )
        {
            self.pending_follow_markers.insert(changed);
        } else {
            self.pending_follow_markers.swap_remove(&changed);
        }
        let mut i = 0;
        while let Some(&marker) = self.pending_follow_markers.get_index(i) {
            if let Some(event) = self.footsteps_hand_event(marker, changed) {
                self.emit(event);
                self.pending_follow_markers.swap_remove_index(i);
            } else {
                i += 1;
            }
        }
    }

    fn footsteps_hand_event(&self, marker: i64, changed: i64) -> Option<PowerEvent> {
        use crate::card_id::{FOLLOW_THE_FOOTSTEPS, FOLLOW_THE_FOOTSTEPS_DBF};
        let hand = self
            .tag_by_alias(marker, &["TAG_SCRIPT_DATA_NUM_1", "2"])
            .and_then(strict_int)
            .unwrap_or(0);
        let carrier = self.tag_int(marker, "CREATOR");
        let owner = self.controller_of(marker);
        let script_num_2 = self
            .tag_by_alias(marker, &["TAG_SCRIPT_DATA_NUM_2", "3"])
            .and_then(strict_int)
            .unwrap_or(0);
        if script_num_2 != FOLLOW_THE_FOOTSTEPS_DBF
            || (changed != marker
                && changed != hand
                && changed != carrier
                && !matches!(self.card_id_str(changed), "CAP_002e" | FOLLOW_THE_FOOTSTEPS))
            || owner <= 0
            || hand <= 0
            || carrier <= 0
            || hand == carrier
            || self.player_id_of_entity(self.tag_int(marker, "ATTACHED")) != owner
            || self.controller_of(hand) != owner
            || self.controller_of(carrier) != owner
            || self.tag_of(hand, "ZONE") != Some("HAND")
            || self.entities.get(&hand)?.origin.identity_changed
        {
            return None;
        }
        let sources = [
            self.tag_int(hand, "CREATOR"),
            self.tag_int(hand, "DISPLAYED_CREATOR"),
        ];
        if !sources.contains(&carrier) || sources.iter().any(|&id| id != 0 && id != carrier) {
            return None;
        }
        // 载体随从自身的战吼也可能触发发现；玩家标记与原跟随足迹附魔都必须指向同一条物理链路。
        let granted = self.card_id_str(carrier) == FOLLOW_THE_FOOTSTEPS
            || self.entities.iter().any(|(&id, e)| {
                e.card_id == "CAP_002e"
                    && self.controller_of(id) == owner
                    && self.tag_int(id, "ATTACHED") == carrier
                    && matches!(
                        self.tag_int(id, "CREATOR_DBID"),
                        0 | FOLLOW_THE_FOOTSTEPS_DBF
                    )
                    && self.creator_card_id_of(id).as_deref() == Some(FOLLOW_THE_FOOTSTEPS)
            });
        if !granted {
            return None;
        }
        let play_seq = self
            .play_stack
            .iter()
            .rev()
            .find(|frame| frame.block_type == BlockType::Play)
            .filter(|frame| frame.entity_id == carrier && frame.actor_controller == owner)
            .and_then(|frame| NonZeroI64::new(frame.seq));
        Some(PowerEvent::FootstepsHandSource {
            hand,
            carrier,
            marker,
            controller: owner,
            play_seq,
        })
    }

    pub(super) fn stitched_spell_choice(&self, enchantment: i64) -> Option<Box<(i64, String)>> {
        let frame = self.play_stack.last()?;
        let host = frame.target_entity_id?;
        let [choice] = frame.card().hand_choices.as_slice() else {
            return None;
        };
        if frame.block_type != BlockType::Power
            || frame.actor_controller <= 0
            || self.card_id_str(frame.entity_id) != "TOY_822"
            || choice.source_card != "TOY_822"
            || self.tag_int(enchantment, "CREATOR") != frame.entity_id
            || self.tag_int(enchantment, "ATTACHED") != host
            || self.controller_of(host) != frame.actor_controller
            || self.tag_of(host, "ZONE") != Some("PLAY")
            || self.tag_of(host, "CARDTYPE") != Some("MINION")
        {
            return None;
        }
        let selected = choice.selected?;
        let face = self.card_id_str(selected);
        (!face.is_empty() && self.tag_of(selected, "CARDTYPE") == Some("SPELL"))
            .then(|| Box::new((host, face.to_owned())))
    }

    pub(super) fn bind_suspicious_hand(&mut self, frame: &PlayFrame) {
        let births = &frame.card().suspicious_births;
        if births.is_empty() {
            return;
        }
        // 被选中的 `SETASIDE` 选项可能被弃置并另加一张独立副本入手；须在猜牌前绑定同一次战吼的标记与手牌副本。
        let source = frame.entity_id;
        let mut hands = births.iter().copied().filter(|&id| {
            let creator = self.tag_int(id, "CREATOR");
            self.tag_of(id, "ZONE") == Some("HAND")
                && self.tag_int(id, "DISPLAYED_CREATOR") == source
                && self.controller_of(id) == frame.actor_controller
                && (creator == 0 || creator == source)
        });
        let mut markers = births.iter().copied().filter(|&id| {
            self.card_id_str(id) == "REV_000e"
                && self.tag_int(id, "CREATOR") == source
                && self.tag_int(id, "ATTACHED") == source
        });
        let (Some(marker), None) = (markers.next(), markers.next()) else {
            return;
        };
        let original_hand = match (hands.next(), hands.next()) {
            (Some(hand), None) => NonZeroI64::new(hand),
            _ => None,
        };
        let play_seq = self.play_stack.last().and_then(|play| {
            (play.block_type == BlockType::Play && play.entity_id == source)
                .then(|| NonZeroI64::new(play.seq))
                .flatten()
        });
        if let (Some(play_seq), Some(source_card)) = (
            play_seq,
            crate::card_id::suspicious_discoverer(self.card_id_str(source)),
        ) {
            if let Some(entity) = self.entity_mut(marker) {
                entity.suspicious_discovery = Some(Box::new(SuspiciousDiscovery {
                    source_card,
                    play_seq,
                    original_hand,
                }));
            }
        }
    }

    fn suspicious_guess_copy(&self, frame: &PlayFrame, choice: &HandChoice) -> Option<PowerEvent> {
        let marker = frame.entity_id;
        let source = self.tag_int(marker, "CREATOR");
        let source_card = crate::card_id::suspicious_discoverer(self.card_id_str(source))?;
        let guessed = choice.selected?;
        let guesser = self.controller_of(guessed);
        let owner = frame.actor_controller;
        if self.local_player_id <= 0
            || self.spectating
            || self.catchup_guard
            || self.in_game_reset()
            || frame.block_type != BlockType::Trigger
            || owner <= 0
            || guesser <= 0
            || guesser == owner
            || self.card_id_str(marker) != "REV_000e"
            || self.controller_of(marker) != owner
            || self.tag_int(marker, "ATTACHED") != source
            || self.tag_of(guessed, "ZONE") != Some("HAND")
            || self.tag_int(guessed, "DISPLAYED_CREATOR") != source
            || self.entities.get(&guessed)?.origin.identity_changed
        {
            return None;
        }
        let (target, known, received) = if owner == self.local_player_id {
            let original = self.tag_int(marker, "HIDDEN_CHOICE");
            if self.tag_int(original, "CREATOR") != source
                || self.tag_int(original, "DISPLAYED_CREATOR") != source
                || self.controller_of(original) != owner
            {
                return None;
            }
            (guessed, original, None)
        } else if guesser == self.local_player_id {
            let discovery = self
                .entities
                .get(&marker)?
                .suspicious_discovery
                .as_deref()?;
            if discovery.source_card != source_card || self.tag_int(guessed, "CREATOR") != marker {
                return None;
            }
            let face = self.card_id_str(guessed);
            let original = discovery.original_hand.map(NonZeroI64::get).filter(|&id| {
                let creator = self.tag_int(id, "CREATOR");
                let other_face = self.card_id_str(id);
                self.tag_of(id, "ZONE") == Some("HAND")
                    && self.controller_of(id) == owner
                    && self.tag_int(id, "DISPLAYED_CREATOR") == source
                    && (creator == 0 || creator == source)
                    && self
                        .entities
                        .get(&id)
                        .is_some_and(|e| !e.origin.identity_changed)
                    && (other_face.is_empty() || other_face == face)
            });
            // 即使对手已装备或变形原牌，猜中后的奖励复制依然公开可见。
            (
                original.unwrap_or(guessed),
                guessed,
                Some((discovery.play_seq, NonZeroI64::new(guessed)?)),
            )
        } else {
            return None;
        };
        let face = self.card_id_str(known);
        let target_face = self.card_id_str(target);
        if (known == target && received.is_none())
            || face.is_empty()
            || self.entities.get(&known)?.origin.identity_changed
            || self.entities.get(&target)?.origin.identity_changed
            || (!target_face.is_empty() && target_face != face)
        {
            return None;
        }
        Some(PowerEvent::SuspiciousGuessCopy {
            hand: target,
            received,
            source,
            source_card: source_card.to_owned(),
            controller: self.controller_of(target),
            card_id: face.to_owned(),
        })
    }

    pub(super) fn emit_unchosen_hand_options(&mut self, frame: &PlayFrame) {
        let hand_choices = &frame.card().hand_choices;
        if hand_choices.is_empty() || self.is_bg() || self.synthesized_snapshot_active {
            return;
        }
        for choice in hand_choices {
            if !choice.entered_hand {
                continue;
            }
            if choice.source_card == "REV_000e" {
                if let Some(copy) = self.suspicious_guess_copy(frame, choice) {
                    self.emit(copy);
                }
                continue;
            }
            // 四个拼装组件并非最终入手成品槽位的互斥备选卡。
            if choice.options.len() > 3 {
                continue;
            }
            let Some(target) = choice.selected else {
                continue;
            };
            let from_source = |id| {
                let creator = self.tag_int(id, "CREATOR");
                let displayed = self.tag_int(id, "DISPLAYED_CREATOR");
                self.controller_of(id) == frame.actor_controller
                    && (creator == frame.entity_id || displayed == frame.entity_id)
                    && (creator == 0 || creator == frame.entity_id)
                    && (displayed == 0 || displayed == frame.entity_id)
                    && self
                        .entities
                        .get(&id)
                        .is_some_and(|e| !e.origin.identity_changed)
            };
            if self.tag_of(target, "ZONE") != Some("HAND") || !from_source(target) {
                continue;
            }
            let cards: Vec<_> = choice
                .options
                .iter()
                .copied()
                .filter(|&id| {
                    id != target
                        && from_source(id)
                        && matches!(
                            self.tag_of(id, "ZONE"),
                            Some("SETASIDE" | "GRAVEYARD" | "REMOVEDFROMGAME")
                        )
                })
                .map(|id| self.card_id_str(id))
                .filter(|face| !face.is_empty())
                .map(str::to_owned)
                .collect();
            let cost_delta = crate::card_id::powered_discover_cost_delta(&choice.source_card)
                .filter(|_| {
                    if frame.block_type != BlockType::Power {
                        return false;
                    }
                    let play_powered = self
                        .play_stack
                        .iter()
                        .rfind(|p| {
                            p.block_type == BlockType::Play
                                && p.entity_id == frame.entity_id
                                && p.actor_controller == frame.actor_controller
                        })
                        .is_some_and(|p| p.card().discover_discount_active);
                    let is_valid_gbl = |id: i64| {
                        self.card_id_str(id) == "GBL_003e"
                            && self.tag_of(id, "ZONE") == Some("PLAY")
                            && self.tag_int(id, "ATTACHED") == target
                            && self.tag_int(id, "CREATOR") == frame.entity_id
                            && self.controller_of(id) == frame.actor_controller
                    };
                    let gbl_discount = crate::card_id::strip_set_prefix(&choice.source_card)
                        == "WW_404"
                        && (choice.discount_enchantment.is_some_and(is_valid_gbl)
                            || frame
                                .card()
                                .gbl_discount_candidates
                                .iter()
                                .copied()
                                .any(is_valid_gbl));
                    play_powered || gbl_discount
                });
            if !cards.is_empty() || cost_delta.is_some() {
                self.emit(PowerEvent::UnchosenHandOptions {
                    target,
                    source: frame.entity_id,
                    source_card: choice.source_card.clone(),
                    cards,
                    cost_delta,
                });
            }
        }
    }

    fn note_discover_products(&mut self, choice: PendingDiscover, selected: i64) {
        let (Some(effect), Some(controller), Some(play_seq)) = (
            choice.source_entity_id,
            choice.player_id,
            choice.deck_effect_play,
        ) else {
            return;
        };
        let source = if self.card_id_str(effect) == "EDR_102t" {
            let Some((source, seq)) = self.jump_scare_choice(effect) else {
                return;
            };
            if seq != play_seq {
                return;
            }
            source
        } else {
            effect
        };
        let Ok(options) = <[i64; 3]>::try_from(choice.option_entities) else {
            return;
        };
        if options[0] == options[1] || options[1] == options[2] || options[0] == options[2] {
            return;
        }
        let Some(frame) = self.play_stack.last_mut().filter(|frame| {
            frame.block_type == BlockType::Power
                && frame.entity_id == effect
                && frame.actor_controller == controller
        }) else {
            return;
        };
        frame.card_mut().discover_products = Some(Box::new(DiscoverProducts {
            source,
            play_seq,
            options,
            selected,
            hand: Vec::new(),
            deck: Vec::new(),
            board: Vec::new(),
        }));
    }

    pub(super) fn emit_discover_products(&mut self, frame: &PlayFrame) {
        let Some(choice) = &frame.card().discover_products else {
            return;
        };
        let actor = frame.actor_controller;
        let source = choice.source;
        let proxy = frame.entity_id;
        let id = self.card_id_str(source);
        let to_board = id == "DEEP_999t3";
        let (selected_entity, other_entities, selected_zone, other_zone) = if to_board {
            let ([summon], [left, right], []) = (
                choice.board.as_slice(),
                choice.hand.as_slice(),
                choice.deck.as_slice(),
            ) else {
                return;
            };
            (*summon, [*left, *right], "PLAY", "HAND")
        } else {
            let [left, right] = choice.deck.as_slice() else {
                return;
            };
            let hand = match choice.hand.as_slice() {
                [new] => *new,
                [] if proxy != source => choice.selected,
                _ => return,
            };
            (hand, [*left, *right], "HAND", "DECK")
        };
        if !matches!(id, "TLC_514" | "EDR_882" | "DEEP_999t3")
            || self.direct_deck_effect_play(source, id) != Some(choice.play_seq)
        {
            return;
        }
        let linked = |entity, zone| {
            let creator = self.tag_int(entity, "CREATOR");
            let displayed = self.tag_int(entity, "DISPLAYED_CREATOR");
            self.controller_of(entity) == actor
                && self.tag_of(entity, "ZONE") == Some(zone)
                && (creator == source || creator == proxy || displayed == source)
                && (creator == 0 || creator == source || creator == proxy)
                && (displayed == 0 || displayed == source)
        };
        if !linked(selected_entity, selected_zone)
            || !other_entities.iter().all(|&e| linked(e, other_zone))
        {
            return;
        }
        if to_board
            && (self.synthesized_snapshot_active
                || self.tag_of(selected_entity, "CARDTYPE") != Some("MINION")
                || choice
                    .options
                    .iter()
                    .chain([&selected_entity])
                    .chain(other_entities.iter())
                    .any(|e| {
                        self.entities
                            .get(e)
                            .is_none_or(|entity| entity.origin.identity_changed)
                    }))
        {
            return;
        }
        let mut selected = None;
        let mut others = Vec::new();
        for entity in choice.options {
            let face = self.card_id_str(entity);
            let valid_option = linked(entity, "GRAVEYARD")
                || (proxy != source
                    && ((entity == selected_entity && linked(entity, "HAND"))
                        || (entity != selected_entity && linked(entity, "SETASIDE"))));
            if face.is_empty() || self.tag_of(entity, "CARDTYPE") != Some("MINION") || !valid_option
            {
                return;
            }
            if entity == choice.selected {
                selected = Some(face);
            } else {
                others.push(face.to_owned());
            }
        }
        let Some(selected) = selected else { return };
        let face = self.card_id_str(selected_entity);
        if (to_board || !face.is_empty()) && face != selected {
            return;
        }
        let mut unassigned: Vec<_> = others.iter().map(String::as_str).collect();
        for entity in other_entities {
            let face = self.card_id_str(entity);
            if !face.is_empty() {
                let Some(index) = unassigned.iter().position(|&id| id == face) else {
                    return;
                };
                unassigned.swap_remove(index);
            }
        }
        if to_board {
            let Ok(cards) = others.try_into() else { return };
            self.emit(PowerEvent::WorldPillarHand {
                controller: actor,
                source,
                play_seq: choice.play_seq,
                hand: other_entities,
                cards,
            });
        } else {
            self.emit(PowerEvent::DiscoverShuffleResult {
                controller: actor,
                source_entity_id: source,
                source_card_id: id.to_owned(),
                play_seq: choice.play_seq,
                hand_entity_id: selected_entity,
                selected: selected.to_owned(),
                shuffled: others,
            });
        }
    }

    pub(super) fn emit_deck_effect_edge(&mut self, id: i64) {
        // 小鬼马仔的两个小鬼奶奶逐个创建、后揭示，均没有 ZONE_POSITION。
        // 只在该亡语块内确认置底；普通揭示与后续洗牌后的再次 SHOW 不提供顺序。
        if self.tag_of(id, "ZONE") == Some("DECK")
            && self.card_id_str(id) == "JAIL_399t1"
            && self.play_stack.iter().rev().any(|b| {
                b.block_type == BlockType::Trigger && self.card_id_str(b.entity_id) == "JAIL_399"
            })
        {
            self.emit(PowerEvent::DeckEdge {
                entity_id: id,
                controller: self.controller_of(id),
                card_id: self.card_id_of(id),
                edge: hm_contract::types::DeckPositionNamed::Bottom,
                observed_cost: None,
                dredged: false,
            });
        }
    }

    pub(super) fn note_constable_attachment(&mut self, enchantment: i64, target: i64) {
        if self.card_id_str(enchantment) != "CAP_401e"
            || self.tag_of(enchantment, "CARDTYPE") != Some("ENCHANTMENT")
            || self.tag_of(target, "ZONE") != Some("DECK")
            || self.card_id_str(target) != "CAP_400t2t"
        {
            return;
        }
        let Some(effect) = self
            .play_stack
            .last()
            .filter(|f| matches!(f.block_type, BlockType::Power | BlockType::Trigger))
        else {
            return;
        };
        let source = effect.entity_id;
        let controller = effect.actor_controller;
        let owner = self.controller_of(target);
        let Some(play_seq) = self.direct_deck_effect_play(source, "CAP_401") else {
            return;
        };
        if owner <= 0 || owner == controller {
            return;
        }
        self.emit(PowerEvent::EnemyDeckEffectResult {
            source_card_id: "CAP_401".into(),
            controller,
            source_entity_id: source,
            play_seq,
            entity_id: target,
            card_id: "CAP_400t2t".into(),
            moved_to_top: true,
        });
        self.emit(PowerEvent::DeckEdge {
            entity_id: target,
            controller: owner,
            card_id: "CAP_400t2t".into(),
            edge: hm_contract::types::DeckPositionNamed::Top,
            observed_cost: None,
            dredged: false,
        });
    }

    pub(super) fn note_symphony_movement(&mut self, movement: i64, owner: i64) {
        if self.synthesized_snapshot_active {
            return;
        }
        let Some(parent) = self.play_stack.last() else {
            return;
        };
        let source = parent.entity_id;
        if parent.block_type != BlockType::Power
            || crate::card_id::strip_set_prefix(self.card_id_str(source)) != "ETC_085"
            || owner <= 0
            || parent.actor_controller != owner
            || !Self::is_symphony_movement(self.card_id_str(movement))
            || self.tag_of(movement, "ZONE") != Some("PLAY")
            || self.tag_int(movement, "CREATOR") != source
            || ![0, source].contains(&self.tag_int(movement, "DISPLAYED_CREATOR"))
        {
            return;
        }
        let Some(play_seq) = self.direct_deck_effect_play(source, "ETC_085") else {
            return;
        };
        if let Some(parent) = self.play_stack.last_mut() {
            let batch = parent.card_mut().symphony.get_or_insert_with(|| {
                Box::new(SymphonyResolution {
                    play_seq,
                    movement: 0,
                    deck_entities: Vec::new(),
                })
            });
            if batch.movement == 0 {
                batch.movement = movement;
            } else if batch.movement != movement {
                batch.movement = -1;
            }
        }
    }

    pub(super) fn note_symphony_deck_entry(&mut self, entity: i64, controller: i64) {
        let Some(frame) = self.play_stack.last() else {
            return;
        };
        let source = frame.entity_id;
        if frame.card().symphony.is_none()
            || controller != frame.actor_controller
            || self.tag_int(entity, "CREATOR") != source
            || ![0, source].contains(&self.tag_int(entity, "DISPLAYED_CREATOR"))
            || !Self::is_symphony_movement(self.card_id_str(entity))
        {
            return;
        }
        if let Some(batch) = self
            .play_stack
            .last_mut()
            .and_then(PlayFrame::card_opt_mut)
            .and_then(|card| card.symphony.as_mut())
            .filter(|batch| !batch.deck_entities.contains(&entity))
        {
            batch.deck_entities.push(entity);
        }
    }

    fn is_symphony_movement(id: &str) -> bool {
        matches!(
            id,
            "ETC_085t"
                | "ETC_085t2"
                | "ETC_085t3"
                | "ETC_085t4"
                | "ETC_085t6"
                | "ETC_085t7"
                | "ETC_085t8"
        )
    }

    pub(super) fn emit_symphony_result(&mut self, frame: &PlayFrame) {
        let Some(batch) = &frame.card().symphony else {
            return;
        };
        if batch.movement <= 0 {
            return;
        }
        let source = frame.entity_id;
        let selected = self.card_id_str(batch.movement);
        let linked = |id| {
            self.controller_of(id) == frame.actor_controller
                && self.tag_int(id, "CREATOR") == source
                && [0, source].contains(&self.tag_int(id, "DISPLAYED_CREATOR"))
                && self
                    .entities
                    .get(&id)
                    .is_some_and(|e| !e.origin.identity_changed)
        };
        if !Self::is_symphony_movement(selected)
            || !linked(batch.movement)
            || self.is_entity_countered(batch.movement)
            || self.is_entity_countered(source)
            || self.direct_deck_effect_play(source, "ETC_085") != Some(batch.play_seq)
        {
            return;
        }
        // 这六条已观测记录仅锁定本批洗入身份；它们的新牌库位置与后续暗抽仍需独立证据。
        let mut shuffled = Vec::new();
        if batch.deck_entities.len() == 6 {
            for &entity in &batch.deck_entities {
                let face = self.card_id_str(entity);
                if !linked(entity)
                    || !Self::is_symphony_movement(face)
                    || face == selected
                    || shuffled.iter().any(|other| other == face)
                {
                    shuffled.clear();
                    break;
                }
                shuffled.push(face.to_owned());
            }
        }
        self.emit(PowerEvent::SymphonyResolved {
            controller: frame.actor_controller,
            source_entity_id: source,
            play_seq: batch.play_seq,
            movement_entity_id: batch.movement,
            selected: selected.to_owned(),
            shuffled,
        });
    }

    pub(super) fn handle_deck_shuffle(&mut self, t: &str) -> bool {
        let Some(raw) = t.strip_prefix("SHUFFLE_DECK PlayerID=") else {
            return false;
        };
        self.close_pending();
        if let Some(player_id) = js_parse_int(raw).filter(|pid| *pid > 0) {
            self.emit(PowerEvent::DeckShuffled { player_id });
        }
        true
    }

    pub(super) fn player_attachment_creator(&self, effect: i64, player: i64) -> Option<i64> {
        let parent = self.tag_int(effect, "CREATOR");
        let shown = self.tag_int(effect, "DISPLAYED_CREATOR");
        (parent > 0
            && player > 0
            && (shown == 0 || shown == parent)
            && self.controller_of(effect) == player
            && self.tag_of(effect, "CARDTYPE") == Some("ENCHANTMENT")
            && self.player_id_of_entity(self.tag_int(effect, "ATTACHED")) == player)
            .then_some(parent)
    }

    fn discover_player(&self, choice: &PendingDiscover) -> Option<i64> {
        if let Some(player) = choice.player_id.filter(|player| *player > 0) {
            return Some(player);
        }
        // Some ranked logs name neither player at startup. These battlecries and
        // their player enchantments offer cards to their own controller.
        let source = choice.source_entity_id?;
        let face = self.card_id_str(source);
        if !matches!(face, "SCH_507" | "SCH_507e" | "GDB_874" | "GDB_874e")
            || choice.source_card_id.as_deref() != Some(face)
        {
            return None;
        }
        let actor = self.play_stack.last()?;
        let owner = self.controller_of(source);
        (owner > 0
            && actor.entity_id == source
            && actor.actor_controller == owner
            && matches!(actor.block_type, BlockType::Power | BlockType::Trigger)
            && !choice.cards.is_empty()
            && choice
                .cards
                .iter()
                .all(|c| self.controller_of(c.entity_id) == owner))
        .then_some(owner)
    }

    fn discover_parent(&self, choice: &PendingDiscover, player: i64) -> Option<i64> {
        let effect = choice.source_entity_id?;
        if choice.source_card_id.as_deref()? != self.card_id_str(effect) {
            return None;
        }
        match self.card_id_str(effect) {
            crate::card_id::DARK_GIFT_PROXY => self.dark_gift_proxy_parent(effect, player),
            "SCH_507e" => {
                let trigger = self.play_stack.last()?;
                if trigger.block_type != BlockType::Trigger
                    || trigger.entity_id != effect
                    || trigger.actor_controller != player
                {
                    return None;
                }
                let mut source = effect;
                let mut seen = Vec::new();
                while self.card_id_str(source) == "SCH_507e" {
                    if seen.contains(&source) || self.tag_int(source, "TAG_ONE_TURN_EFFECT") != 1 {
                        return None;
                    }
                    seen.push(source);
                    source = self.player_attachment_creator(source, player)?;
                }
                (self.card_id_str(source) == "SCH_507" && self.controller_of(source) == player)
                    .then_some(source)
            }
            crate::card_id::ASTROBIOLOGIST_EFFECT => {
                let parent = self.player_attachment_creator(effect, player)?;
                (self.card_id_str(parent) == crate::card_id::ASTROBIOLOGIST
                    && self.controller_of(parent) == player
                    && self.play_stack.last().is_some_and(|f| {
                        f.block_type == BlockType::Trigger
                            && f.entity_id == effect
                            && f.actor_controller == player
                    }))
                .then_some(parent)
            }
            _ => None,
        }
    }

    fn pair_dark_gift_option(&self, proxy: i64, option: &mut DiscoverChoice, owner: i64) {
        let listed = option.entity_id;
        // Some clients put the entity in HAS_DARK_GIFT while choosing, then set it to 1.
        // A boolean alone never identifies a particular gift.
        let minion = match self.tag_of(listed, "CARDTYPE") {
            Some("SPELL") => self
                .tag_of(listed, "TAG_SCRIPT_DATA_ENT_1")
                .and_then(strict_int)
                .unwrap_or(0),
            Some("MINION") => listed,
            _ => return,
        };
        let explicit = self
            .tag_of(minion, "DARK_GIFT_ENTITY")
            .and_then(strict_int)
            .filter(|&id| id > 1);
        let legacy = self
            .tag_of(minion, "HAS_DARK_GIFT")
            .and_then(strict_int)
            .filter(|&id| id > 1);
        let gift = if listed == minion {
            explicit.or(legacy).unwrap_or(0)
        } else {
            listed
        };
        if minion <= 0
            || gift <= 0
            || minion == gift
            || explicit.is_some_and(|id| id != gift)
            || legacy.is_some_and(|id| id != gift)
            || self
                .tag_of(gift, "TAG_SCRIPT_DATA_ENT_1")
                .is_some_and(|value| !strict_int(value).is_some_and(|id| id == 0 || id == minion))
            || self.card_id_str(listed) != option.card_id
            || self.tag_of(gift, "IS_NIGHTMARE_BONUS") != Some("1")
            || self.tag_of(gift, "CARDTYPE") != Some("SPELL")
            || self.tag_of(minion, "CARDTYPE") != Some("MINION")
            || [gift, minion].iter().any(|&id| {
                self.card_id_str(id).is_empty()
                    || self.tag_of(id, "CREATOR").and_then(strict_int) != Some(proxy)
                    || self.controller_of(id) != owner
                    || self.tag_of(id, "ZONE") != Some("SETASIDE")
                    || self
                        .entities
                        .get(&id)
                        .is_none_or(|entity| entity.concealed_face)
            })
        {
            return;
        }
        let linked = |id| crate::events::DiscoverLinkedCard {
            entity_id: id,
            card_id: self.card_id_of(id),
        };
        if listed == gift {
            option.dark_gift_minion = Some(linked(minion));
        } else {
            option.dark_gift = Some(linked(gift));
        }
    }

    pub(super) fn emit_discover_snapshot(&mut self) {
        let Some(d) = self.pending_discover.as_ref() else {
            return;
        };
        if !d.choice_type.eq_ignore_ascii_case("GENERAL")
            || d.cards.is_empty()
            || d.cards
                .iter()
                .any(|choice| matches!(choice.card_id.as_str(), "TIME_000ta" | "TIME_000tb"))
        {
            // Keep / Rewind uses the same choice type as Discover. Either token
            // identifies the prompt before the remaining option reaches the log.
            return;
        }
        if d.source_card_id.as_deref() == Some("CATA_614") {
            if let Some(effect) = self
                .play_stack
                .iter_mut()
                .rfind(|frame| matches!(frame.block_type, BlockType::Power | BlockType::Trigger))
                .filter(|frame| {
                    Some(frame.entity_id) == d.source_entity_id
                        && Some(frame.actor_controller) == d.player_id
                })
            {
                effect.card_mut().informant_offers.clone_from(&d.cards);
            }
        }
        let player = self.discover_player(d);
        let parent = player.and_then(|player| self.discover_parent(d, player));
        let mut cards = d.cards.clone();
        if let Some((proxy, owner)) = d.source_entity_id.zip(player).filter(|&(id, owner)| {
            !self.is_bg()
                && owner > 0
                && self.controller_of(id) == owner
                && d.source_card_id.as_deref() == Some(crate::card_id::DARK_GIFT_PROXY)
                && self.card_id_str(id) == crate::card_id::DARK_GIFT_PROXY
        }) {
            for card in &mut cards {
                self.pair_dark_gift_option(proxy, card, owner);
            }
        }
        let ev = PowerEvent::Discover {
            choice_id: d.id,
            player_id: player,
            source_card_id: d.source_card_id.clone().filter(|s| !s.is_empty()),
            source_entity_id: d.source_entity_id.filter(|v| *v != 0),
            originating_card_id: parent.map(|id| self.card_id_of(id)),
            originating_entity_id: parent,
            cards,
        };
        self.emit(ev);
    }

    pub(super) fn flush_discover(&mut self) {
        self.emit_discover_snapshot();
        self.pending_discover = None;
    }

    /// 定夺缓存的 `CREATE_GAME`。快照头部 `GameEntity` 的 STEP 已进入 `MAIN_*` / `FINAL_*`
    /// 说明这局早就开打了——同一局的重连快照，而不是新对局：标 `reconnect` 让 Tracker 走
    /// 快照恢复而不是 `resetAfterGame`，并打开 `synthesized_snapshot_active`，使随后整副牌库 /
    /// 整手牌的 `CREATED→DECK/HAND` 按「快照对齐」而不是对局中「获得」处理。
    ///
    /// 解析器是否 `running` 不参与判定：客户端内重连（running）与「先回主界面再重连」
    /// （tracker 离场时已 reset，running=false）走同一条路，由 Tracker 按自己是否仍在局内分流。
    pub(super) fn settle_pending_create_game(&mut self) {
        let Some(pending) = self.pending_create_game.take() else {
            return;
        };
        let step = step_of_snapshot_head(&pending.lines);
        let reconnect = is_in_game_step(&step);
        self.reset_game();
        self.running = true;
        self.synthesized_snapshot_active = reconnect;
        self.resumed_from_snapshot = reconnect;
        self.live_definitions = !reconnect;
        self.emit(PowerEvent::GameStart {
            synthesized: None,
            reconnect: if reconnect { Some(true) } else { None },
            log_time: pending.log_time.clone().filter(|s| !s.is_empty()),
        });
        for line in &pending.lines {
            self.handle_power(line, pending.log_time.as_deref());
        }
    }
}
