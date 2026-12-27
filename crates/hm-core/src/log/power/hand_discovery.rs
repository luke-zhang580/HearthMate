//! 手牌发现与牌库检视追踪：追踪术、月光指引、交织宿命、锻造复制与药剂调配的入手法则。

use super::*;
use crate::card_id::{
    deck_discover_copy_limit, discovers_into_hand_from_deck, is_basic_concoction, strip_set_prefix,
    BENEVOLENT_BANKER, GRIFTAH_TRUSTED_VENDOR, INTERTWINED_FATE, MOONLIT_GUIDANCE,
    NAIELLE_TRACKING_POWER, POTION_BELT,
};
use crate::events::{HandDiscoveryCard, HandDiscoveryKind, OriginDefinition};

const PATH_OF_THE_MOON: &str = "DED_002e";

impl PowerLogParser {
    pub(super) fn note_hand_discovery_entry(
        &mut self,
        entity: i64,
        controller: i64,
        from: &str,
        to: &str,
        revealed_by_block: bool,
    ) {
        let enters = to == "HAND" && matches!(from, "CREATED" | "SETASIDE");
        let consumed = from == "HAND" && to == "SETASIDE";
        let draws = from == "DECK" && to == "HAND";
        let enters_play = to == "PLAY" && matches!(from, "HAND" | "CREATED" | "SETASIDE");
        if (!enters && !consumed && !draws && !enters_play)
            || self.is_bg()
            || self.setup_phase
            || self.synthesized_snapshot_active
            || self.in_game_reset()
            || controller <= 0
        {
            return;
        }
        if enters_play {
            self.note_moonlit_play_entry(entity, controller, from);
            return;
        }
        let Some(frame) = self.play_stack.last() else {
            return;
        };
        let source_card = self.card_id_str(frame.entity_id);
        if draws {
            if frame.block_type == BlockType::Trigger && source_card == PATH_OF_THE_MOON {
                self.note_moonlit_original_draw(
                    frame.entity_id,
                    entity,
                    controller,
                    revealed_by_block,
                );
                return;
            }
            if frame.block_type == BlockType::Power
                && frame.actor_controller == controller
                && discovers_into_hand_from_deck(source_card)
                && (source_card != NAIELLE_TRACKING_POWER || frame.hero_power_effect)
                && frame
                    .card()
                    .hand_choices
                    .iter()
                    .any(|choice| choice.source_card == source_card && choice.selected.is_some())
            {
                if let Some(frame) = self.play_stack.last_mut() {
                    frame
                        .card_mut()
                        .hand_discovery
                        .get_or_insert_with(Default::default)
                        .deck_arrivals
                        .push(entity);
                }
            }
            return;
        }
        if frame.concoction_mix().is_some() && controller == frame.actor_controller {
            if let Some(mix) = self
                .play_stack
                .last_mut()
                .and_then(PlayFrame::card_opt_mut)
                .and_then(|card| card.concoction_mix.as_mut())
            {
                if consumed {
                    mix.ingredients.push(entity);
                } else if from == "CREATED" {
                    mix.products.push(entity);
                }
            }
            return;
        }
        let source = strip_set_prefix(source_card);
        if !enters
            || frame.block_type != BlockType::Power
            || (!matches!(source, GRIFTAH_TRUSTED_VENDOR | POTION_BELT)
                && deck_discover_copy_limit(source_card).is_none())
            || (controller != frame.actor_controller && source != GRIFTAH_TRUSTED_VENDOR)
        {
            return;
        }
        let kind = if controller == frame.actor_controller {
            HandDiscoveryKind::Selected
        } else {
            HandDiscoveryKind::Counterfeit
        };
        let Some(arrival) = self.hand_discovery_card(entity, controller, source_card, kind) else {
            return;
        };
        if let Some(frame) = self.play_stack.last_mut() {
            let receipts = frame
                .card_mut()
                .hand_discovery
                .get_or_insert_with(Default::default);
            if !receipts
                .arrivals
                .iter()
                .any(|card| card.entity_id == entity)
            {
                receipts.arrivals.push(arrival);
            }
        }
    }

    pub(super) fn note_concoction_mix(&mut self, source: i64) {
        let [.., belt, trigger] = self.play_stack.as_slice() else {
            return;
        };
        if belt.block_type != BlockType::Power
            || trigger.block_type != BlockType::Trigger
            || strip_set_prefix(self.card_id_str(belt.entity_id)) != POTION_BELT
            || trigger.entity_id != source
            || belt.actor_controller <= 0
            || trigger.actor_controller != belt.actor_controller
            || self.tag_of(source, "ZONE") != Some("HAND")
            || self.synthesized_snapshot_active
            || self.in_game_reset()
        {
            return;
        }
        if let Some(frame) = self.play_stack.last_mut() {
            frame
                .card_mut()
                .concoction_mix
                .get_or_insert_with(Default::default);
        }
    }

    pub(super) fn finish_hand_discovery(&mut self, frame: &PlayFrame) {
        if let Some(mix) = frame.concoction_mix() {
            self.finish_concoction_mix(frame, mix);
        }
        let receipt = frame.card().hand_discovery.as_deref();
        let tracking_used = frame.hero_power_effect
            && self.card_id_str(frame.entity_id) == NAIELLE_TRACKING_POWER
            && !self.synthesized_snapshot_active;
        if receipt.is_none() && !tracking_used {
            return;
        }
        let source = frame.entity_id;
        let source_card = self.card_id_str(source);
        let controller = frame.actor_controller;
        let Some(play_seq) = self.direct_deck_effect_play(source, source_card) else {
            return;
        };
        if self.is_entity_countered(source) {
            return;
        }
        let empty_receipt = HandDiscovery::default();
        let receipt = receipt.unwrap_or(&empty_receipt);
        let mut cards = if discovers_into_hand_from_deck(source_card) {
            frame
                .card()
                .hand_choices
                .iter()
                .filter(|choice| choice.source_card == source_card)
                .filter_map(|choice| {
                    self.deck_discover_pick(frame, source_card, receipt, choice.selected?)
                })
                .collect()
        } else if let Some(limit) = deck_discover_copy_limit(source_card) {
            self.copied_deck_discover_entries(receipt, frame, source_card, limit)
        } else {
            self.discovered_hand_entries(receipt, source, source_card)
        };
        if strip_set_prefix(source_card) == POTION_BELT {
            if cards.len() > 2 {
                return;
            }
            for (ingredients, product) in &receipt.mixes {
                if cards.iter().any(|card| {
                    card.kind == HandDiscoveryKind::Selected
                        && ingredients.contains(&card.entity_id)
                }) {
                    cards.extend(self.hand_discovery_card(
                        *product,
                        controller,
                        source_card,
                        HandDiscoveryKind::MixedConcoction,
                    ));
                }
            }
        } else if strip_set_prefix(source_card) == GRIFTAH_TRUSTED_VENDOR {
            let selected = cards
                .iter()
                .filter(|card| card.kind == HandDiscoveryKind::Selected)
                .count();
            if selected > 1 || cards.len().saturating_sub(selected) > 1 {
                return;
            }
        }
        // 已观测到的追踪术使用可能在未确认抽牌的情况下结束；保留其序号，避免把上一次结果误作最新结果展示。
        if tracking_used || !cards.is_empty() {
            let source_card_id = source_card.to_owned();
            if source_card == MOONLIT_GUIDANCE {
                self.bind_moonlit_copy(source, play_seq, controller, receipt, &cards);
            }
            self.emit(PowerEvent::HandDiscoveryResult {
                source,
                source_card_id,
                play_seq,
                controller,
                cards,
            });
        }
    }

    fn note_moonlit_play_entry(&mut self, entity: i64, controller: i64, from: &str) {
        if from == "HAND" {
            let turn = self.last_turn;
            if self.nearest_play().is_some_and(|frame| {
                frame.root_hand_play
                    && frame.entity_id == entity
                    && frame.actor_controller == controller
            }) {
                if let Some(copy) = self
                    .entity_mut(entity)
                    .and_then(|entity| entity.moonlit_copy.as_deref_mut())
                    .filter(|copy| copy.turn == turn)
                {
                    copy.played = true;
                }
            }
            return;
        }
        if self.card_id_str(entity) == PATH_OF_THE_MOON {
            let is_guidance = self.play_stack.last().is_some_and(|frame| {
                frame.block_type == BlockType::Power
                    && frame.actor_controller == controller
                    && self.card_id_str(frame.entity_id) == MOONLIT_GUIDANCE
            });
            if let Some(frame) = self.play_stack.last_mut().filter(|_| is_guidance) {
                frame
                    .card_mut()
                    .hand_discovery
                    .get_or_insert_with(Default::default)
                    .moonlit_paths
                    .push(entity);
            }
        }
    }

    fn bind_moonlit_copy(
        &mut self,
        source: i64,
        source_play: NonZeroI64,
        controller: i64,
        receipt: &HandDiscovery,
        cards: &[HandDiscoveryCard],
    ) {
        let ([picked], [path]) = (cards, receipt.moonlit_paths.as_slice()) else {
            return;
        };
        let path = *path;
        let copy = picked.entity_id;
        let turn = self.last_turn;
        let original = self.tag_int(path, "TAG_SCRIPT_DATA_NUM_2");
        if turn <= 0
            || original <= 0
            || [copy, path, source].contains(&original)
            || self.tag_int(path, "CREATOR") != source
            || self.tag_int(path, "TAG_ONE_TURN_EFFECT") != 1
            || self.tag_int(path, "TAG_SCRIPT_DATA_NUM_1") != copy
            || self.player_id_of_entity(self.tag_int(path, "ATTACHED")) != controller
            || self.controller_of(path) != controller
            || self.tag_of(path, "ZONE") != Some("PLAY")
            || self.controller_of(original) != controller
            || self.tag_of(original, "ZONE") != Some("DECK")
            || self
                .deck_discover_linked_entity(copy, source)
                .is_some_and(|linked| linked != original)
            || !self.valid_deck_copy_link(picked, source, Some(original))
        {
            return;
        }
        if let Some(entity) = self.entity_mut(copy) {
            entity.moonlit_copy = Some(Box::new(MoonlitCopy {
                source,
                source_play,
                path,
                original,
                turn,
                played: false,
            }));
        }
    }

    fn note_moonlit_original_draw(
        &mut self,
        path: i64,
        original: i64,
        controller: i64,
        revealed_by_block: bool,
    ) {
        let copy = self.tag_int(path, "TAG_SCRIPT_DATA_NUM_1");
        let Some(binding) = self
            .entities
            .get(&copy)
            .and_then(|entity| entity.moonlit_copy.as_deref())
            .copied()
        else {
            return;
        };
        if binding.turn != self.last_turn
            || binding.path != path
            || binding.original != original
            || self.tag_int(path, "TAG_SCRIPT_DATA_NUM_2") != original
            || self.tag_int(path, "CREATOR") != binding.source
            || self.controller_of(path) != controller
            || self.player_id_of_entity(self.tag_int(path, "ATTACHED")) != controller
        {
            return;
        }
        let played = match self.nearest_play() {
            Some(frame) => {
                frame.root_hand_play
                    && frame.entity_id == copy
                    && frame.actor_controller == controller
                    // 触发器可能在外层 `PLAY` 发布自身移区之前就先完成抽牌。
                    && (binding.played || self.pending_play_zones.iter().any(|zone| {
                        zone.entity_id == copy
                            && zone.block_seq == frame.seq
                            && zone.from == "HAND"
                            && zone.to == "PLAY"
                            && zone.from_controller == Some(controller)
                    }))
            }
            None => binding.played,
        };
        if !played {
            return;
        }
        if let Some(entity) = self.entity_mut(copy) {
            entity.moonlit_copy = None;
        }
        let face = if !revealed_by_block
            && !self.is_bg()
            && self.local_player_id > 0
            && controller > 0
            && controller != self.local_player_id
            && self.tag_by_alias(original, &["REVEALED", "410"]) != Some("1")
        {
            ""
        } else {
            self.visible_discover_face(original, controller)
        };
        self.emit(PowerEvent::HandDiscoveryResult {
            source: binding.source,
            source_card_id: MOONLIT_GUIDANCE.to_owned(),
            play_seq: binding.source_play,
            controller,
            cards: vec![HandDiscoveryCard {
                entity_id: original,
                recipient: controller,
                kind: HandDiscoveryKind::DrawnOriginal,
                card_id: (!face.is_empty()).then(|| face.to_owned()),
                deck_controller: None,
            }],
        });
    }

    fn deck_discover_pick(
        &self,
        frame: &PlayFrame,
        source_card: &str,
        receipt: &HandDiscovery,
        selected: i64,
    ) -> Option<HandDiscoveryCard> {
        let controller = frame.actor_controller;
        if selected == frame.entity_id || self.controller_of(selected) != controller {
            return None;
        }
        let option_face = self.visible_discover_face(selected, controller);
        let kind = HandDiscoveryKind::Selected;
        if !option_face.is_empty() && !kind.matches_face(source_card, option_face) {
            return None;
        }
        let entity = if receipt.deck_arrivals.contains(&selected) {
            selected
        } else {
            // 展示的复制项可能在选择窗口关闭后才被揭示。
            let original = self.deck_discover_linked_entity(selected, frame.entity_id)?;
            if !receipt.deck_arrivals.contains(&original)
                || !matches!(
                    self.tag_of(selected, "ZONE"),
                    Some("SETASIDE" | "GRAVEYARD")
                )
            {
                return None;
            }
            original
        };
        let actual_face = self.visible_discover_face(entity, controller);
        if strip_set_prefix(source_card) == BENEVOLENT_BANKER
            && [selected, entity].into_iter().any(|id| {
                self.tag_of(id, "CARDTYPE")
                    .is_some_and(|kind| !matches!(kind, "SPELL" | "INVALID"))
            })
        {
            return None;
        }
        if self.controller_of(entity) != controller
            || (!actual_face.is_empty()
                && (!kind.matches_face(source_card, actual_face)
                    || (!option_face.is_empty() && actual_face != option_face)))
        {
            return None;
        }
        let face = if option_face.is_empty() {
            actual_face
        } else {
            option_face
        };
        Some(HandDiscoveryCard {
            entity_id: entity,
            recipient: controller,
            kind,
            card_id: (!face.is_empty()).then(|| face.to_owned()),
            deck_controller: None,
        })
    }

    fn visible_discover_face(&self, id: i64, controller: i64) -> &str {
        // R17.18-01：对手牌库内未经 `REVEALED=1` 的实体（含明牌洗入的瘟疫/炸弹与拼点已见牌）在月光指引等发现中同样不透卡面。
        if !self.is_bg()
            && self.local_player_id > 0
            && controller > 0
            && controller != self.local_player_id
            && (self.tag_of(id, "ZONE") == Some("DECK")
                || self
                    .entities
                    .get(&id)
                    .is_some_and(|e| e.hidden_in_deck || e.concealed_face))
            && self.tag_by_alias(id, &["REVEALED", "410"]) != Some("1")
        {
            return "";
        }
        self.card_id_str(id)
    }

    fn deck_discover_linked_entity(&self, option: i64, source: i64) -> Option<i64> {
        let creator = self.tag_int(option, "CREATOR");
        let displayed = self.tag_int(option, "DISPLAYED_CREATOR");
        let copied = self.tag_int(option, "COPIED_FROM_ENTITY_ID");
        let linked = self.tag_int(option, "LINKED_ENTITY");
        let original = if copied > 0 { copied } else { linked };
        (original > 0
            && (creator == source || displayed == source)
            && [0, source].contains(&creator)
            && [0, source].contains(&displayed)
            && [0, original].contains(&linked))
        .then_some(original)
    }

    pub(super) fn deck_discover_option_owner(&self, option: i64, source: i64) -> Option<i64> {
        let entity = if self.tag_of(option, "ZONE") == Some("DECK") {
            option
        } else {
            self.deck_discover_linked_entity(option, source)?
        };
        if self.tag_of(entity, "ZONE") != Some("DECK") {
            return None;
        }
        let owner = self.controller_of(entity);
        (owner > 0).then_some(owner)
    }

    fn has_deck_discover_link(&self, entity: i64) -> bool {
        self.tag_int(entity, "COPIED_FROM_ENTITY_ID") > 0
            || self.tag_int(entity, "LINKED_ENTITY") > 0
    }

    fn copied_deck_discover_entries(
        &self,
        receipt: &HandDiscovery,
        frame: &PlayFrame,
        source_card: &str,
        limit: usize,
    ) -> Vec<HandDiscoveryCard> {
        let source = frame.entity_id;
        let mut choices = frame
            .card()
            .hand_choices
            .iter()
            .filter(|choice| choice.source_card == source_card)
            .filter_map(|choice| choice.selected.map(|entity| (entity, &choice.options)));
        let Some((selected, options)) = choices.next() else {
            return Vec::new();
        };
        let second = choices.next().map(|(entity, _)| entity);
        if source_card == INTERTWINED_FATE {
            if second == Some(selected) || choices.next().is_some() {
                return Vec::new();
            }
            let arrivals = self.discovered_hand_entries(receipt, source, source_card);
            return self.intertwined_fate_entries(frame, &arrivals, [Some(selected), second]);
        }
        if second.is_some() {
            return Vec::new();
        }
        let mut arrivals = self.discovered_hand_entries(receipt, source, source_card);
        let Some(index) = arrivals.iter().position(|card| card.entity_id == selected) else {
            return Vec::new();
        };
        let picked = arrivals.remove(index);
        let original = self.deck_discover_linked_entity(selected, source);
        if !self.valid_deck_copy_link(&picked, source, original)
            || original
                .is_some_and(|id| ![0, frame.actor_controller].contains(&self.controller_of(id)))
        {
            return Vec::new();
        }
        if limit == 1 {
            return vec![picked];
        }
        // 锻造版会额外带入第二张物理复制；实时日志此时未必关联第二张牌或揭示其卡面。
        let mut extra = arrivals.into_iter().filter(|card| {
            card.recipient == picked.recipient
                && !options.contains(&card.entity_id)
                && card
                    .card_id
                    .as_ref()
                    .zip(picked.card_id.as_ref())
                    .is_none_or(|(a, b)| a == b)
                && (!self.has_deck_discover_link(card.entity_id)
                    || self
                        .deck_discover_linked_entity(card.entity_id, source)
                        .is_some_and(|id| id == selected || Some(id) == original))
        });
        if let (Some(card), None) = (extra.next(), extra.next()) {
            vec![picked, card]
        } else {
            vec![picked]
        }
    }

    fn valid_deck_copy_link(
        &self,
        picked: &HandDiscoveryCard,
        source: i64,
        original: Option<i64>,
    ) -> bool {
        let Some(id) = original else {
            return !self.has_deck_discover_link(picked.entity_id);
        };
        let face = self.visible_discover_face(id, self.controller_of(id));
        id != picked.entity_id
            && id != source
            && self.tag_of(id, "ZONE").is_none_or(|zone| zone == "DECK")
            && (face.is_empty() || picked.card_id.as_deref().is_none_or(|id| id == face))
    }

    fn intertwined_fate_entries(
        &self,
        frame: &PlayFrame,
        arrivals: &[HandDiscoveryCard],
        selections: [Option<i64>; 2],
    ) -> Vec<HandDiscoveryCard> {
        let source = frame.entity_id;
        let actor = frame.actor_controller;
        let opponent = (self.players.len() == 2 && self.players.contains_key(&actor))
            .then(|| self.players.keys().copied().find(|&player| player != actor))
            .flatten();
        let owners = selections.map(|entity| {
            entity.and_then(|entity| self.deck_discover_option_owner(entity, source))
        });
        let order = [Some(actor), opponent];
        // 两次选择均被观测到时，两个菜单依次对应施法方牌库与对手牌库；若只见单个未关联菜单，另一菜单可能被跳过而无法区分归属。
        let paired = selections[1].is_some()
            && opponent.is_some()
            && owners
                .iter()
                .zip(order)
                .all(|(&seen, expected)| seen.is_none() || seen == expected);
        selections
            .into_iter()
            .enumerate()
            .filter_map(|(index, entity)| {
                let entity = entity?;
                let mut picked = arrivals
                    .iter()
                    .find(|card| card.entity_id == entity)?
                    .clone();
                let original = self.deck_discover_linked_entity(entity, source);
                if !self.valid_deck_copy_link(&picked, source, original) {
                    return None;
                }
                let owner =
                    owners[index].filter(|&owner| owner == actor || Some(owner) == opponent);
                picked.deck_controller = if paired { order[index] } else { owner };
                Some(picked)
            })
            .collect()
    }

    fn finish_concoction_mix(&mut self, frame: &PlayFrame, mix: &ConcoctionMix) {
        let ([first, second], [product]) = (mix.ingredients.as_slice(), mix.products.as_slice())
        else {
            return;
        };
        let ingredients = [*first, *second];
        let actor = frame.entity_id;
        if first == second
            || ingredients.contains(product)
            || !ingredients.contains(&actor)
            || !ingredients.iter().all(|&id| {
                let face = self.visible_discover_face(id, self.controller_of(id));
                self.controller_of(id) == frame.actor_controller
                    && (face.is_empty() || is_basic_concoction(face))
            })
        {
            return;
        }
        let Some(belt) = self.play_stack.last() else {
            return;
        };
        let creator = self.tag_int(*product, "CREATOR");
        let displayed = self.tag_int(*product, "DISPLAYED_CREATOR");
        if belt.block_type != BlockType::Power
            || strip_set_prefix(self.card_id_str(belt.entity_id)) != POTION_BELT
            || belt.actor_controller != frame.actor_controller
            || ![0, actor].contains(&creator)
            || ![0, actor, belt.entity_id].contains(&displayed)
        {
            return;
        }
        if let Some(frame) = self.play_stack.last_mut() {
            frame
                .card_mut()
                .hand_discovery
                .get_or_insert_with(Default::default)
                .mixes
                .push((ingredients, *product));
        }
    }

    fn discovered_hand_entries(
        &self,
        receipt: &HandDiscovery,
        source: i64,
        source_card: &str,
    ) -> Vec<HandDiscoveryCard> {
        receipt
            .arrivals
            .iter()
            .filter_map(|arrival| {
                let entity = arrival.entity_id;
                let creator = self.tag_int(entity, "CREATOR");
                let displayed = self.tag_int(entity, "DISPLAYED_CREATOR");
                if (creator != source && displayed != source)
                    || ![0, source].contains(&creator)
                    || ![0, source].contains(&displayed)
                    || self.controller_of(entity) != arrival.recipient
                {
                    return None;
                }
                if arrival.card_id.is_some() {
                    // 药剂调配可在原料牌入场可见后再将其移出退役。
                    return Some(arrival.clone());
                }
                self.hand_discovery_card(entity, arrival.recipient, source_card, arrival.kind)
                    .or_else(|| {
                        receipt
                            .mixes
                            .iter()
                            .any(|(ingredients, _)| ingredients.contains(&entity))
                            .then(|| arrival.clone())
                    })
            })
            .collect()
    }

    fn hand_discovery_card(
        &self,
        entity_id: i64,
        recipient: i64,
        source_card: &str,
        kind: HandDiscoveryKind,
    ) -> Option<HandDiscoveryCard> {
        let entity = self.entities.get(&entity_id)?;
        if entity.origin.definition != OriginDefinition::LiveCreationObserved
            || entity.origin.initial_controller != Some(recipient)
            || entity.origin.identity_changed
            || recipient <= 0
        {
            return None;
        }
        let face = self.card_id_str(entity_id);
        if !face.is_empty() && !kind.matches_face(source_card, face) {
            return None;
        }
        Some(HandDiscoveryCard {
            entity_id,
            recipient,
            kind,
            card_id: (!face.is_empty()).then(|| face.to_owned()),
            deck_controller: None,
        })
    }
}

impl PlayFrame {
    fn concoction_mix(&self) -> Option<&ConcoctionMix> {
        self.card().concoction_mix.as_deref()
    }
}
