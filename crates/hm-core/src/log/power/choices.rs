//! 选择：Choices / ChosenEntities（发现、留牌）、发现快照、牌库洗入与牌库效果边、CREATE_GAME 的待定结算。

use super::*;

impl PowerLogParser {
    pub(super) fn handle_entity_choices(&mut self, rest: &str) {
        if let Some(head) = RE_CHOICES_HEAD.captures(rest) {
            self.chosen_deck_top = false;
            // 新 head 到达时不得 flush 重发旧快照（跨轮询批次会短暂显示上一轮选项）。
            // 有进行中的选择则先发清除，再开始积累新候选；单批次 head+候选路径不受影响。
            if let Some(prev) = self.pending_discover.take() {
                self.emit(PowerEvent::DiscoverEnd {
                    choice_id: Some(prev.id),
                });
            }
            let pid = self.resolve_player_ref(head[2].trim());
            self.pending_discover = Some(PendingDiscover {
                id: js_parse_int(&head[1]).unwrap_or(0),
                player_id: if pid != 0 { Some(pid) } else { None },
                choice_type: head[3].to_owned(),
                source_card_id: None,
                source_entity_id: None,
                cards: Vec::new(),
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
            if let Some(d) = self.pending_discover.as_mut() {
                if let Some(id) = entity {
                    d.source_entity_id = Some(id);
                }
                if let Some(c) = card_m {
                    d.source_card_id = Some(c);
                } else if let Some(c) = entity_card {
                    d.source_card_id = Some(c);
                }
            }
            return;
        }
        if let Some(ent) = RE_CHOICES_ENTITY.captures(rest) {
            let raw_ref = &ent[2];
            let entity = self.resolve_ref(raw_ref);
            let card_m = RE_REF_BRACKET_CARD
                .captures(raw_ref)
                .map(|c| c[1].to_owned())
                .filter(|c| !c.is_empty());
            let card_id = card_m
                .or_else(|| {
                    entity
                        .map(|id| self.card_id_of(id))
                        .filter(|c| !c.is_empty())
                })
                .unwrap_or_default();
            let entity_id = entity.unwrap_or(0);
            if entity_id != 0 && !card_id.is_empty() {
                if let Some(d) = self.pending_discover.as_mut() {
                    d.cards.push(DiscoverChoice { entity_id, card_id });
                }
            }
            self.emit_discover_snapshot();
        }
    }

    pub(super) fn handle_entities_chosen(&mut self, rest: &str) {
        if let Some(head) = RE_CHOSEN_HEAD.captures(rest) {
            let choice_id = js_parse_int(&head[1]).unwrap_or(0);
            self.chosen_deck_top = self.pending_discover.as_ref().is_some_and(|d| {
                d.id == choice_id && d.source_card_id.as_deref() == Some("CAP_403")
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
            });
        } else if self.chosen_deck_top {
            if let Some(ent) = RE_CHOSEN_ENTITY.captures(rest) {
                self.chosen_deck_top = false;
                if let Some(copy) = self.resolve_ref(&ent[1]) {
                    let original = self.tag_int(copy, "LINKED_ENTITY");
                    if original > 0 && self.tag_of(original, "ZONE") == Some("DECK") {
                        let card_id = self.card_id_of(copy);
                        self.emit(PowerEvent::DeckEdge {
                            entity_id: original,
                            controller: self.controller_of(original),
                            card_id,
                            edge: hm_contract::types::DeckPositionNamed::Top,
                        });
                    }
                }
            }
        }
    }

    pub(super) fn emit_deck_effect_edge(&mut self, id: i64) {
        // 小鬼马仔的两个小鬼奶奶逐个创建、后揭示，均没有 ZONE_POSITION。
        // 只在该亡语块内确认置底；普通揭示与后续洗牌后的再次 SHOW 不提供顺序。
        if self.tag_of(id, "ZONE") == Some("DECK")
            && self.card_id_str(id) == "JAIL_399t1"
            && self
                .play_stack
                .iter()
                .rev()
                .any(|b| b.block_type == "TRIGGER" && self.card_id_str(b.entity_id) == "JAIL_399")
        {
            self.emit(PowerEvent::DeckEdge {
                entity_id: id,
                controller: self.controller_of(id),
                card_id: self.card_id_of(id),
                edge: hm_contract::types::DeckPositionNamed::Bottom,
            });
        }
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

    pub(super) fn emit_discover_snapshot(&mut self) {
        let Some(d) = self.pending_discover.as_ref() else {
            return;
        };
        if !d.choice_type.eq_ignore_ascii_case("GENERAL") || d.cards.is_empty() {
            return;
        }
        let ev = PowerEvent::Discover {
            choice_id: d.id,
            player_id: d.player_id.filter(|v| *v != 0),
            source_card_id: d.source_card_id.clone().filter(|s| !s.is_empty()),
            source_entity_id: d.source_entity_id.filter(|v| *v != 0),
            cards: d.cards.clone(),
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
