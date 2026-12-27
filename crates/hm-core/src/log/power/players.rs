//! 玩家与座位：玩家引用解析（名字 / 实体 / 控制者）、本地玩家判定与纠正、未命名对手认领、战棋座位与
//! 战斗玩家别名、GameInfo / PLAYER_ID / PLAYSTATE 等玩家级行。

use super::*;

impl PowerLogParser {
    /// 玩家引用 → playerId。名字匹配必须精确：子串匹配会把 `Bob#1` 的发现事件
    /// 归给 `Bob#12`。先按完整 BattleTag 全等，引用不带 `#` 时再按去掉 `#id` 的全名全等。
    /// 数字引用：`[… player=N]` 的 `player=` 是 PlayerID，`id=N` 与裸数字是 EntityID。
    pub(super) fn resolve_player_ref(&self, r: &str) -> i64 {
        let name = r.trim();
        if !name.is_empty() {
            for p in self.players.values() {
                if p.name.as_deref() == Some(name) {
                    return p.player_id;
                }
            }
            if !name.contains('#') {
                let mut matches = self.players.values().filter(|p| {
                    p.name
                        .as_deref()
                        .is_some_and(|pn| pn.rsplit_once('#').map_or(pn, |(base, _)| base) == name)
                });
                if let Some(p) = matches.next() {
                    return if matches.next().is_none() {
                        p.player_id
                    } else {
                        0
                    };
                }
            }
        }
        // player= is a PlayerID, whereas id= is an EntityID. Entity 2 is
        // commonly player 1: interpreting player=2 as entity 2 swaps owners.
        if let Some(caps) = RE_PLAYER_REF_PLAYER.captures(r) {
            let pid = js_parse_int(&caps[1]).unwrap_or(0);
            return if self.players.contains_key(&pid) {
                pid
            } else {
                0
            };
        }
        if let Some(caps) = RE_REF_BRACKET_ID.captures(r) {
            let eid = js_parse_int(&caps[1]).unwrap_or(0);
            return self.player_id_of_entity(eid);
        }
        // 裸数字是 EntityID（与 PLAYSTATE 的 `handle_play_state`、`ref_entity_id` 同口径）：是玩家
        // 实体就取其 PlayerID，GameEntity / 非玩家实体 / 未知 id 为 0。
        if RE_ALL_DIGITS.is_match(name) {
            return js_parse_int(name).map_or(0, |eid| self.player_id_of_entity(eid));
        }
        0
    }

    /// 实体的「控制者」：玩家实体取其 PlayerID，其余取 CONTROLLER 标签（GameEntity / 未知为 0）。
    pub(super) fn controller_of(&self, entity_id: i64) -> i64 {
        let pid = self.player_id_of_entity(entity_id);
        if pid != 0 {
            return pid;
        }
        if entity_id == self.game_entity_id {
            return 0;
        }
        self.tag_int(entity_id, "CONTROLLER")
    }

    pub(super) fn player_id_of_entity(&self, entity_id: i64) -> i64 {
        for p in self.players.values() {
            if p.entity_id == entity_id {
                return p.player_id;
            }
        }
        0
    }

    /// 把尚未落名的非本地玩家认领为 `name`，返回 `(playerId, entityId)`。
    /// 歧义（0 或 ≥2 个候选）不认领。哨兵名 `UNKNOWN HUMAN PLAYER` 只解析、不写入 name，
    /// 以免挡住随后的真实 BattleTag。
    pub(super) fn claim_unnamed_opponent(&mut self, name: &str) -> Option<(i64, i64)> {
        let mut candidates: Vec<i64> = Vec::new();
        for p in self.players.values() {
            if p.name.is_some() || p.entity_id == 0 {
                continue;
            }
            if self.local_player_id != 0 && p.player_id == self.local_player_id {
                continue;
            }
            candidates.push(p.player_id);
        }
        if candidates.len() != 1 {
            return None;
        }
        let pid = candidates[0];
        let slot = self.players.get_mut(&pid)?;
        if !name.is_empty() && name != UNKNOWN_PLAYER {
            slot.name = Some(name.to_owned());
        }
        Some((slot.player_id, slot.entity_id))
    }

    /// 本地玩家的交手对手（大厅 id）；本地玩家未解析时为 0。
    pub(super) fn bg_next_opp_pid(&self) -> i64 {
        self.bg_next_opp_by_pid
            .get(&self.local_player_id)
            .copied()
            .unwrap_or(0)
    }

    /// 战棋酒馆座位：本地玩家已知时，唯一一个非本地玩家槽的实体 id。
    pub(super) fn bg_seat_entity(&self) -> Option<i64> {
        if !self.is_bg() || self.local_player_id == 0 {
            return None;
        }
        let mut seats = self
            .players
            .values()
            .filter(|p| p.player_id != self.local_player_id && p.entity_id != 0);
        let seat = seats.next()?;
        seats.next().is_none().then_some(seat.entity_id)
    }

    /// 解析不到的玩家名 → 酒馆座位，并按回合给别名认领主人。
    pub(super) fn bg_seat_entity_for_alias(&mut self, name: &str) -> Option<i64> {
        if name.is_empty() || name == "GameEntity" || name.starts_with('[') {
            return None;
        }
        let eid = self.bg_seat_entity()?;
        if !self.bg_seat_alias_owner.contains_key(name) {
            let in_combat = self.last_turn > 0 && self.last_turn % 2 == 0;
            let owner = if in_combat && self.bg_seat_named_turn != self.last_turn {
                self.bg_next_opp_pid()
            } else {
                0
            };
            self.bg_seat_alias_owner.insert(name.to_owned(), owner);
            if owner > 0 {
                self.bg_seat_named_turn = self.last_turn;
                self.emit(PowerEvent::PlayerName {
                    player_id: owner,
                    name: name.to_owned(),
                });
            }
        }
        Some(eid)
    }

    /// `BACON_CURRENT_COMBAT_PLAYER_ID` 落在改名后的酒馆座位上：该名字就是这名出战者的
    /// BattleTag（hsbgtracker 同口径；Duo 里接力上场的对手队友也靠它认名）。
    pub(super) fn note_bg_combat_player_alias(&mut self, reference: &str, value: &str) {
        let name = reference.trim();
        let pid = js_parse_int(value).unwrap_or(0);
        if pid <= 0 || !self.bg_seat_alias_owner.contains_key(name) {
            return;
        }
        if self.bg_seat_alias_owner.get(name) == Some(&pid) {
            return;
        }
        self.bg_seat_alias_owner.insert(name.to_owned(), pid);
        self.bg_seat_named_turn = self.last_turn;
        self.emit(PowerEvent::PlayerName {
            player_id: pid,
            name: name.to_owned(),
        });
    }
}

impl PowerLogParser {
    pub(super) fn handle_game_info(&mut self, t: &str) {
        if let Some(m) = RE_GI_BUILD.captures(t) {
            self.meta.build_number = js_parse_int(&m[1]);
        } else if let Some(m) = RE_GI_GAMETYPE.captures(t) {
            // 构筑双人模式（37.0）的数值写法统一成名字；类型变化时记一行「未支持的模式」
            let gt = match &m[1] {
                "14" => "GT_HEARTHSTONE_DUOS_RANDOMS",
                "15" => "GT_HEARTHSTONE_DUOS_TEAMS",
                other => other,
            }
            .to_owned();
            if hm_contract::game_type::is_constructed_duos(Some(&gt))
                && self.meta.game_type.as_deref() != Some(gt.as_str())
            {
                self.push_diag_note(format!(
                    "未支持的模式：GameType={}（构筑双人模式；本局不记战绩，对手区可能混入队友）",
                    &m[1]
                ));
            }
            self.meta.game_type = Some(gt);
            self.fill_queued_zero_tags();
        } else if let Some(m) = RE_GI_FORMAT.captures(t) {
            self.meta.format_type = Some(m[1].to_owned());
        } else if let Some(m) = RE_GI_SCENARIO.captures(t) {
            self.meta.scenario_id = js_parse_int(&m[1]);
        } else if let Some(m) = RE_GI_PLAYERNAME.captures(t) {
            let pid = js_parse_int(&m[1]).unwrap_or(0);
            let name = m[2].trim().to_owned();
            let named = !name.is_empty() && name != UNKNOWN_PLAYER;
            self.name_lines_seen = self.name_lines_seen.saturating_add(1);
            match self.players.get_mut(&pid) {
                Some(slot) => {
                    if named {
                        slot.name = Some(name.clone());
                        slot.name_from_game_info = true;
                    }
                }
                None => {
                    self.players.insert(
                        pid,
                        PlayerSlot {
                            player_id: pid,
                            entity_id: 0,
                            name: if named { Some(name.clone()) } else { None },
                            name_from_game_info: named,
                        },
                    );
                }
            }
            if named {
                self.printed_names = self.printed_names.saturating_add(1);
                self.emit(PowerEvent::PlayerName {
                    player_id: pid,
                    name,
                });
            }
            self.try_resolve_local_from_names();
            if self.local_via_names {
                self.flush_deferred_local();
            }
            return;
        }
        // 每局 6–10 行 DebugPrintGame，下游按快照幂等：只在 meta 真变化时发
        let key = format!(
            "{}|{}|{}|{}",
            self.meta
                .build_number
                .map(|v| v.to_string())
                .unwrap_or_default(),
            self.meta.game_type.clone().unwrap_or_default(),
            self.meta.format_type.clone().unwrap_or_default(),
            self.meta
                .scenario_id
                .map(|v| v.to_string())
                .unwrap_or_default(),
        );
        if key == self.last_meta_key {
            return;
        }
        self.last_meta_key = key;
        self.emit(PowerEvent::GameMeta {
            build_number: self.meta.build_number,
            game_type: self.meta.game_type.clone(),
            format_type: self.meta.format_type.clone(),
            scenario_id: self.meta.scenario_id,
        });
    }

    /// 天梯局对手初始为 `UNKNOWN HUMAN PLAYER`，唯一有名者即本地；好友局 / 观战双方真名同批打印，
    /// 先被命名者只是暂定，由 `note_setup_reveal` 用调度期揭示交叉校验（冲突 → 不记战绩）。
    pub(super) fn try_resolve_local_from_names(&mut self) {
        if self.players.len() < 2 {
            return;
        }
        let named: Vec<i64> = self
            .players
            .values()
            .filter(|p| p.name.is_some() && p.name_from_game_info)
            .map(|p| p.player_id)
            .collect();
        if named.len() >= 2 {
            // 好友局真实行序：调度期揭示先锁定本地（弱启发），双方真名随后才到。揭示只发生在
            // 本地玩家身上，本地槽也被命名 → 与名字解析同等可信。名字先到的旧行序
            // 走下面单名分支、由 note_setup_reveal 交叉校验，不受影响
            let local_named = self
                .players
                .get(&self.local_player_id)
                .is_some_and(|p| p.name.is_some() && p.name_from_game_info);
            if self.local_player_id != 0
                && !self.local_via_names
                && self.local_conflict_pid == 0
                && local_named
                && !self.is_bg()
            {
                self.local_via_names = true;
            }
            return;
        }
        if named.len() != 1 {
            return;
        }
        let named_pid = named[0];
        if self.local_player_id == 0 {
            self.set_local_player(named_pid, true);
            return;
        }
        // CREATE_GAME 常先揭示起手、后打印 BattleTag：弱启发已锁同一 pid 时升级为名字解析。
        if !self.local_via_names && named_pid == self.local_player_id {
            self.local_via_names = true;
            return;
        }
        // 天梯 / 休闲 / 竞技场只打印本地一人的 BattleTag，唯一真名者就是本地：压过弱启发
        // （真机缺陷 #7 / #8：弱启发锁错一方后名字永远纠正不回来，我方起手被当成对手手牌、
        // 终局又因「仅弱启发」不记战绩）。战棋的名字口径不同、观战时被揭示的是被观战者，都不改认
        // 名字行未到齐时「只有一个真名」还不算唯一（好友局第二个真名可能在下一行）
        let all_name_lines = self.name_lines_seen >= self.players.len();
        if !self.local_via_names && all_name_lines && !self.is_bg() && !self.spectating {
            self.correct_local_to_named(named_pid);
        }
    }

    /// 弱启发锁定的本地与唯一真名玩家不一致：改认后者（`local_via_names = true`）并记一条诊断。
    /// `localPlayer` 若还压着（开局阶段内，见 `local_emit_deferred`）由随后的
    /// [`PowerLogParser::flush_deferred_local`] 发更正后的；已发过则立即补发一次更正。
    pub(super) fn correct_local_to_named(&mut self, named_pid: i64) {
        let weak_pid = self.local_player_id;
        self.local_player_id = named_pid;
        self.local_via_names = true;
        let src = self.weak_local_src.as_ref().map_or_else(
            || "未记录".to_owned(),
            |s| {
                format!(
                    "实体 {} {} 区 {} 阶段 {}",
                    s.entity_id,
                    if s.card_id.is_empty() {
                        "?"
                    } else {
                        &s.card_id
                    },
                    s.zone,
                    s.phase
                )
            },
        );
        let note = format!(
            "弱启发锁定的本地玩家 {weak_pid} 与唯一真名玩家 {named_pid} 不一致，改认后者；锁定来源：{src}{}",
            if self.local_emit_deferred {
                ""
            } else {
                "（localPlayer 已先发出，此前事件已按旧本地归属）"
            }
        );
        if self.diag_notes.len() >= UNRECORDED_NOTES_MAX {
            self.diag_notes.remove(0);
        }
        self.diag_notes.push(note);
        if !self.local_emit_deferred {
            let name = self.players.get(&named_pid).and_then(|p| p.name.clone());
            self.emit(PowerEvent::LocalPlayer {
                player_id: named_pid,
                name,
            });
        }
    }

    /// 发出压着的 `localPlayer`（见 `local_emit_deferred`）。不在压着时是空操作。
    pub(super) fn flush_deferred_local(&mut self) {
        if !self.local_emit_deferred {
            return;
        }
        self.local_emit_deferred = false;
        let player_id = self.local_player_id;
        if player_id == 0 {
            return;
        }
        let name = self.players.get(&player_id).and_then(|p| p.name.clone());
        self.emit(PowerEvent::LocalPlayer { player_id, name });
    }

    /// 开局 / 调度阶段手牌揭示只发生在本地玩家身上；牌库区（`DECK`）揭示可能来自任一方开局效果
    /// （如 `JAIL_430`、`JAIL_397`、`GIL_826` 等），不得用于锁定本地玩家或判定双名冲突。
    pub(super) fn note_setup_reveal(&mut self, entity_id: i64, controller: i64, zone: &str) {
        if controller == 0 || zone != "HAND" {
            return;
        }
        // 只用开局 / 调度阶段。MAIN 里对手打出牌也会 SHOW_ENTITY 且 zone 仍是 HAND，
        // 不能凭 lastTurn≤1 把对方出牌当成「本地手牌揭示」而标冲突。
        if !self.setup_phase && !self.mulligan_phase {
            return;
        }
        if self.local_player_id == 0 {
            self.weak_local_src = Some(WeakLocalSrc {
                entity_id,
                card_id: self.card_id_of(entity_id),
                zone: zone.to_owned(),
                phase: if self.setup_phase {
                    "setup"
                } else {
                    "mulligan"
                },
            });
            // 开局阶段内、DebugPrintGame 还没打印（2026 行序）：先只在解析器内锁定，`localPlayer`
            // 等名字确认 / 更正后再发（真机缺陷 #7，见 `local_emit_deferred`）
            if self.setup_phase && self.meta.game_type.is_none() {
                self.local_player_id = controller;
                self.local_via_names = false;
                self.local_emit_deferred = true;
            } else {
                self.set_local_player(controller, false);
            }
            return;
        }
        // 只有 DebugPrintGame 同批打印了双方真名（好友局 / 观战）时「先被命名者」才是暂定的；
        // 对手名字是调度期认领来的（天梯 / 休闲 / 竞技场）不算双名：本地已由唯一打印的 BattleTag
        // 确认，调度期对手的牌被揭示（开局效果等）不是反证
        if controller != self.local_player_id
            && self.local_via_names
            && self.local_conflict_pid == 0
            && self.printed_names >= 2
            && !self.is_bg()
        {
            self.local_conflict_pid = controller;
        }
    }

    pub(super) fn set_local_player(&mut self, player_id: i64, via_names: bool) {
        if self.local_player_id != 0 {
            return;
        }
        self.local_player_id = player_id;
        self.local_via_names = via_names;
        let name = self.players.get(&player_id).and_then(|p| p.name.clone());
        self.emit(PowerEvent::LocalPlayer { player_id, name });
    }

    /// PLAYSTATE 的实体引用可能是玩家名、数字实体 id 或 `[]` 引用，统一解析到 playerId。
    pub(super) fn handle_play_state(&mut self, reference: &str, value: &str) {
        let r = reference.trim();
        let mut pid = 0;
        if RE_ALL_DIGITS.is_match(r) {
            pid = self.player_id_of_entity(js_parse_int(r).unwrap_or(0));
        } else if r.starts_with('[') {
            pid = match self.resolve_ref(r) {
                Some(id) => self.player_id_of_entity(id),
                None => 0,
            };
        } else {
            // 不提前退出：同名多槽时取**最后**一个匹配
            for p in self.players.values() {
                if p.name.as_deref() == Some(r) {
                    pid = p.player_id;
                }
            }
            if pid == 0 {
                if let Some((claimed_pid, _)) = self.claim_unnamed_opponent(r) {
                    pid = claimed_pid;
                }
            }
        }
        if pid == 0 {
            return;
        }
        if value == "CONCEDED" {
            // 开局已写 PLAYING，投降只能覆盖非终局态；日志止于 CONCEDED（无后续 LOST）时结果仍可判
            let prev = self.results_by_pid.get(&pid).map(String::as_str);
            if prev.is_none() || prev == Some("PLAYING") || prev == Some("INVALID") {
                self.results_by_pid.insert(pid, "CONCEDED".to_owned());
            }
            return;
        }
        self.results_by_pid.insert(pid, value.to_owned());
    }

    /// 玩家实体的 TEAM_ID（战棋 Duo；无该 tag 返回 `None`）。
    pub(super) fn team_id_of(&self, player_id: i64) -> Option<i64> {
        let slot = self.players.get(&player_id)?;
        let raw = self.tag_of(slot.entity_id, "TEAM_ID")?;
        js_parse_int(raw)
    }
}

impl PowerLogParser {
    /// 玩家实体的 `HERO_ENTITY`：当前英雄换成新实体（旧英雄仍留在 `hero_wanted` 以免被回收）。
    pub(super) fn apply_hero_entity_tag(&mut self, id: i64, value: &str) {
        let pid = self.player_id_of_entity(id);
        if pid == 0 {
            return;
        }
        let hero_eid = js_parse_int(value).unwrap_or(0);
        if hero_eid != 0 {
            self.hero_wanted.insert(hero_eid, pid);
            self.current_hero_by_pid.insert(pid, hero_eid);
        } else {
            self.current_hero_by_pid.shift_remove(&pid);
        }
        let card = self.card_id_of(hero_eid);
        if !card.is_empty() {
            self.emit_hero(pid, hero_eid, &card);
        }
    }

    /// 只有 Player 实体上的 `PLAYER_ID` 定义玩家槽。战棋英雄实体也带它（大厅身份），
    /// 以前一律改写玩家槽：本地玩家的槽被指到英雄实体，7 名对手各生出一个假玩家槽。
    /// 非 Player 实体的改发 entityTag，由战棋包按大厅身份建档。
    pub(super) fn apply_player_id_tag(&mut self, id: i64, tag: &str, value: &str) {
        let is_player_entity =
            self.tag_of(id, "CARDTYPE") == Some("PLAYER") || self.player_id_of_entity(id) != 0;
        if !is_player_entity {
            self.emit_entity_tag(id, tag, value);
            return;
        }
        let pid = js_parse_int(value).unwrap_or(0);
        if pid == 0 {
            return;
        }
        match self.players.get_mut(&pid) {
            Some(slot) => slot.entity_id = id,
            None => {
                self.players.insert(
                    pid,
                    PlayerSlot {
                        player_id: pid,
                        entity_id: id,
                        name: None,
                        name_from_game_info: false,
                    },
                );
            }
        }
    }
}

impl PowerLogParser {
    /// 构筑当前英雄：有 `HERO_ENTITY` 时只认该实体；尚未绑定时只认 PLAY 区，
    /// 避免手牌 / 牌库 / SETASIDE 英雄牌的印刷 HEALTH/ARMOR 盖掉场上英雄。
    pub(super) fn is_constructed_current_hero(&self, id: i64) -> bool {
        let pid = self.tag_int(id, "CONTROLLER");
        let current = if pid != 0 {
            self.current_hero_by_pid.get(&pid).copied()
        } else {
            None
        };
        match current {
            Some(cur) => cur == id,
            None => self.tag_of(id, "ZONE") == Some("PLAY"),
        }
    }
}
