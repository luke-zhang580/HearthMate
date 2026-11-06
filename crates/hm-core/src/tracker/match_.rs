//! `archive/electron-ts:src/main/trackerMatch.ts` 的机械翻译：日志时间锚 + `MatchRecord` 组装。
//!
//! # 本波未移植的部分
//!
//! 受控重试队列（`deliverMatch` / `queueMatchWrite` / `flushPendingMatchWrites` /
//! `spillPendingMatchWrites` / `replayPendingMatchSpill` / `pendingMatchWritesVM`）
//! 依赖 `setTimeout` 与磁盘 spill（`pendingMatches.ts`），属 hm-app 的 IO 层；
//! [`super::Tracker`] 只负责组装 `MatchRecord` 并投给 `on_match`。
//!
//! # `hs/logTime` 走 [`crate::log::time`]
//!
//! `logTimeOfDayMs` / `dayStartMs` / `sessionDayStartMs` / `LogDayCursor` 只有
//! [`crate::log::time`] 一份实现（早先的重复实现已删；小数秒、会话目录日期、跨日游标的
//! 用例两边都留着）。
//!
//! `anchoredLogTimeMs` 的折日要走**本地时区**（TS `new Date(y, m, d)`）：Rust 无 tz 数据，
//! 由 [`super::Tracker::local_offset`] 注入（默认 UTC），传给
//! [`crate::log::time::anchored_log_time_ms`]（A1-09：该函数必须显式收时区，不再有 UTC 特化版）。

use crate::collate::compare_card_name;
use crate::log::arena::parse_hearthstone_session_dir_start_ms;
use crate::log::time::{
    anchored_log_time_ms, cursor_first_line_day, day_start_ms, log_time_of_day_ms,
    session_day_start_ms,
};
use crate::types::{MatchPlayedCard, MatchRecord, SessionRecapVM, StreakResult, StreakVM};

use super::Tracker;

/// `sha256(sessionKey + '\0' + logTime)` 的十六进制（TS `onGameStart` 的 `matchSourceKey`）。
///
/// `sourceKey` 会写进 `matches.json` 并被冷启动追赶用来去重，必须与 TS 逐字节一致，
/// 不能换一种摘要函数——否则老用户升级后同一局会被重复记账
/// （[`crate::util::sha256_hex`]，FIPS 180-4 向量锁在其单测里）。
#[must_use]
pub fn match_source_key(session_key: &str, log_time: &str) -> String {
    let mut buf = Vec::with_capacity(session_key.len() + 1 + log_time.len());
    buf.extend_from_slice(session_key.as_bytes());
    buf.push(0);
    buf.extend_from_slice(log_time.as_bytes());
    crate::util::sha256_hex(&buf)
}

/// 会话目录 + CREATE_GAME 行时刻 → 战绩来源键，与 [`Tracker`] 开局时写进
/// `cs.match_source_key` 的**同一口径**（会话键先取目录名并转小写）。
///
/// WP-4E：本局 Power.log 片段按它归档，事后凭战绩的 `sourceKey` 找回。会话键为空时 `None`
/// （此时战绩也没有来源键）。
#[must_use]
pub fn match_source_key_for_session(log_session_key: &str, log_time: &str) -> Option<String> {
    let key = super::stable_session_key(log_session_key)?;
    (!key.is_empty()).then(|| match_source_key(&key, log_time))
}

impl Tracker {
    /// 行内时间 → 绝对毫秒（TS `logTimestamp`，L7）。
    ///
    /// 追赶行走 [`crate::log::time::LogDayCursor`]，**全程在墙钟帧**：起始日是目录名日期零点、
    /// 上限是 `to_wall(mtime)`，出口逐条 `from_wall`（B1-07；与竞技场解析器同构）。
    pub(crate) fn log_timestamp(&mut self, log_time: Option<&str>) -> Option<i64> {
        let tod = log_time_of_day_ms(log_time)?;
        if self.catchup {
            if !self.log_day_cursor.active() {
                self.init_catchup_cursor(tod);
            }
            if self.log_day_cursor.active() {
                let limit = if self.log_session_anchor_ts != 0 {
                    self.log_session_anchor_ts
                } else {
                    self.now_ms()
                };
                let wall = self
                    .log_day_cursor
                    .resolve(tod, self.local_offset.to_wall(limit));
                return Some(self.local_offset.from_wall(wall));
            }
        }
        let anchor = if self.catchup {
            self.log_session_anchor_ts
        } else {
            self.now_ms()
        };
        if anchor == 0 {
            return None;
        }
        anchored_log_time_ms(tod, anchor, &self.local_offset)
    }

    /// 追赶游标初始化（首个带时间的追赶事件到达时，`first_tod` 是它的日内毫秒）。
    ///
    /// 两个来源取**更晚**的首行日期（只往后挪，与竞技场 P2-13 同口径）：
    /// 1. 会话目录名（[`Tracker::catchup_session_start_wall`]）：日期 + 完整启动时刻作首行参照（A1-01 ①）；
    /// 2. watcher 预扫的文件尾锚定（[`Tracker::catchup_day_hint`]，A1-01 ② / B1-08）：
    ///    会话跨多日、或 Power.log 超 64 MiB 从会话中途起放时，只有它知道首行在哪一天。
    fn init_catchup_cursor(&mut self, first_tod: i64) {
        let (day, reference) = self.catchup_session_start_wall();
        self.log_day_cursor.reset_with_reference(day, reference);
        if let Some(hint) = self.catchup_day_hint {
            let base = cursor_first_line_day(day, reference, first_tod);
            let hinted = cursor_first_line_day(hint.day_ms, hint.first_tod_ms, first_tod);
            if hinted > base {
                self.log_day_cursor
                    .reset_with_reference(hint.day_ms, hint.first_tod_ms);
            }
        }
    }

    /// 会话起点（TS `catchupStartDayMs` 的扩展）：`(起始日零点, 首行参照时刻)`，**墙钟帧**。
    ///
    /// 目录名 `Hearthstone_YYYY_MM_DD_HH_MM_SS` 是本地墙钟：日期即起始日、时分秒即参照；
    /// 只有日期时无参照；目录名没有日期时回落「mtime 所在的本地日」（无参照）。
    fn catchup_session_start_wall(&self) -> (i64, i64) {
        if !self.log_session_key.is_empty() {
            let base = self
                .log_session_key
                .trim_end_matches(['/', '\\'])
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&self.log_session_key);
            let start = parse_hearthstone_session_dir_start_ms(base);
            if start > 0 {
                let day = day_start_ms(start);
                return (day, start - day);
            }
            let from_dir = session_day_start_ms(base);
            if from_dir != 0 {
                return (from_dir, -1);
            }
        }
        if self.log_session_anchor_ts != 0 {
            (
                day_start_ms(self.local_offset.to_wall(self.log_session_anchor_ts)),
                -1,
            )
        } else {
            (0, -1)
        }
    }

    /// 注入 watcher 预扫得出的追赶起始日（见 [`Tracker::catchup_day_hint`]）。
    pub fn set_catchup_day_hint(&mut self, hint: Option<crate::log::time::CatchupDayHint>) {
        self.catchup_day_hint = hint;
    }

    /// 把已打牌表转成战绩条目（TS `playedList`）。
    #[must_use]
    pub fn played_list(&self, map: &indexmap::IndexMap<String, i64>) -> Vec<MatchPlayedCard> {
        // 每张牌只查一次卡库（T-06）：排序用的费用随条目暂存
        let mut list: Vec<(MatchPlayedCard, i64)> = map
            .iter()
            .map(|(card_id, count)| {
                let card = self.cards.get(card_id);
                (
                    MatchPlayedCard {
                        card_id: card_id.clone(),
                        name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                        count: *count,
                    },
                    card.map_or(0, |c| c.cost),
                )
            })
            .collect();
        // count 降序，同 count 按费用再按名
        list.sort_by(|a, b| {
            b.0.count
                .cmp(&a.0.count)
                .then(a.1.cmp(&b.1))
                .then_with(|| compare_card_name(&a.0.name, &b.0.name))
        });
        list.into_iter().map(|(vm, _)| vm).collect()
    }

    /// TS `buildMatchRecord`。
    #[must_use]
    pub fn build_match_record(
        &self,
        result: &str,
        turns: i64,
        recorded_at: Option<i64>,
        duration_override_sec: Option<i64>,
    ) -> MatchRecord {
        let now = self.now_ms();
        // IR2-I-01：战棋 / 佣兵不用构筑卡组，排队也不写 Decks.log——`active_*` 只是上一局构筑留下的，
        // 照写会让战棋前四（WON）记进那副卡组的战绩。竞技场 / 乱斗的卡组照旧写（乱斗另有
        // `drop_stale_brawl_deck` 守卫）。
        let deckless = self.bg.bg_mode
            || crate::game_type::is_deckless_type(self.cs.meta.game_type.as_deref());
        let mut rec = MatchRecord {
            ts: recorded_at.unwrap_or(now),
            source_key: self.cs.match_source_key.clone(),
            game_type: self.cs.meta.game_type.clone(),
            format_type: self.cs.meta.format_type.clone(),
            scenario_id: self.cs.meta.scenario_id,
            my_class: self.class_of_player(self.cs.my_player_id),
            opp_class: self.class_of_player(self.resolve_opp_pid(None)),
            my_name: self.cs.my_name.clone(),
            // 战棋大厅 8 人无「对手」概念（L-21）
            opp_name: if self.bg.bg_mode {
                None
            } else {
                self.cs.opp_name.clone()
            },
            result: result.to_string(),
            turns,
            deck_name: (!deckless && !self.active_name.is_empty())
                .then(|| self.active_name.clone()),
            deck_code: if deckless {
                None
            } else {
                self.active_code.clone()
            },
            duration_sec: duration_override_sec.unwrap_or_else(|| {
                if self.game_start_wall != 0 {
                    ((now - self.game_start_wall) as f64 / 1000.0).round() as i64
                } else {
                    0
                }
            }),
            my_played: Some(self.played_list(&self.cs.my_played)),
            opp_played: Some(self.played_list(&self.cs.opp_played)),
            timeline: (!self.bg.bg_mode).then(|| self.cs.play_timeline.to_vec()),
            coin_play: self.cs.opening_coin_play,
            // WP-4B（F1-02）：调度记录；战棋 / 没见到起手时缺省
            mulligan: self.mulligan_record(),
            ..MatchRecord::default()
        };
        // 保留日志中真实英雄身份；新皮肤暂缺职业时，后续卡库更新可据此只补缺职业。
        if !self.bg.bg_mode {
            for (key, player_id) in [
                ("myHero", self.cs.my_player_id),
                ("oppHero", self.resolve_opp_pid(None)),
            ] {
                if let Some(hero) = self.cs.heroes.get(&player_id).filter(|id| !id.is_empty()) {
                    rec.extra
                        .insert(key.into(), serde_json::Value::String(hero.clone()));
                }
            }
        }
        // WP-4A（F1-03）：结算写入对手原型——只对标准赛制的构筑 PvP，与悬浮层实时显示同一个判定
        if !self.bg.bg_mode
            && crate::game_type::archetype_names_apply(
                rec.game_type.as_deref(),
                rec.format_type.as_deref(),
            )
        {
            if let Some(db) = self.archetypes.as_ref() {
                let played: Vec<String> = self.cs.opp_played.keys().cloned().collect();
                rec.opp_archetype = db.classify_for_record(rec.opp_class.as_deref(), &played);
            }
        }

        if self.bg.bg_mode {
            // 战棋 TURN 每个「商店+战斗」循环推进 2
            rec.turns = (turns as f64 / 2.0).ceil() as i64;
            // B3-02：按 playerId → 英雄的权威映射取（占位迁移后指向真英雄），取不到再退回
            // 「我方英雄」实体；占位英雄（无 cardId / TB_BaconShop_HERO_PH）不写进战绩。
            let my_hero = self
                .bg
                .hero_entry_for_player(self.cs.my_player_id)
                .or_else(|| self.bg.heroes_bg.get(&self.bg.bg_my_hero_eid))
                .filter(|h| {
                    !h.hero_card_id.is_empty()
                        && !crate::bg::session::is_bg_hero_placeholder(&h.hero_card_id)
                });
            if let Some(hero) = my_hero {
                if !hero.hero_card_id.is_empty() {
                    rec.bg_hero_card_id = Some(hero.hero_card_id.clone());
                    rec.bg_hero_name = Some(
                        self.cards
                            .get(&hero.hero_card_id)
                            .map_or_else(|| hero.hero_card_id.clone(), |c| c.name.clone()),
                    );
                }
                if let Some(place) = hero.place {
                    rec.bg_place = Some(place);
                    // 战棋以前四为胜；Duo 只有 4 队、名次 1–4，以前二为胜（B3-11，CR-18）
                    let win_cutoff = if crate::game_type::is_battlegrounds_duo(
                        self.cs.meta.game_type.as_deref(),
                    ) {
                        2
                    } else {
                        4
                    };
                    rec.result = if place <= win_cutoff { "WON" } else { "LOST" }.to_string();
                }
            }
            // `bgLastCombat` 由落库点接（`bg::view::snapshot_bg_board_export`）——它要 `bgVM()`，
            // 而 `bgVM()` 是 `&mut self`，这个函数拿的是 `&self`。
        }
        rec
    }
}

/// WP-4A（F1-03）：结算写入 `oppArchetype`。
#[cfg(test)]
mod archetype_record_tests {
    use crate::test_support::MapCardsDb;
    use crate::tracker::{ArchetypeDb, ArchetypeHit, Tracker};
    use crate::types::MatchOppArchetype;
    use std::sync::{Arc, Mutex};

    /// 每次判定调用的入参（职业，已打牌）。
    type Calls = Arc<Mutex<Vec<(Option<String>, Vec<String>)>>>;

    /// 记下每次调用的入参；有两张以上已打牌就判「face」。
    #[derive(Default)]
    struct FakeDb {
        calls: Calls,
    }

    impl ArchetypeDb for FakeDb {
        fn match_archetype(
            &self,
            _klass: Option<&str>,
            _played: &[String],
            _lang: &str,
        ) -> Option<ArchetypeHit> {
            None
        }
        fn classify_for_record(
            &self,
            klass: Option<&str>,
            played: &[String],
        ) -> Option<MatchOppArchetype> {
            if let Ok(mut c) = self.calls.lock() {
                c.push((klass.map(str::to_owned), played.to_vec()));
            }
            (played.len() >= 2).then(|| MatchOppArchetype {
                id: "face".into(),
                cloud_id: Some(815),
                confidence: Some(0.6),
                ..MatchOppArchetype::default()
            })
        }
    }

    fn tracker(game_type: &str, played: &[&str]) -> (Tracker, Calls) {
        let db = FakeDb::default();
        let calls = Arc::clone(&db.calls);
        let mut t = Tracker::new(Box::new(MapCardsDb::default())).with_archetypes(Box::new(db));
        t.cs.meta.game_type = Some(game_type.into());
        t.cs.meta.format_type = Some("FT_STANDARD".into());
        for id in played {
            t.cs.opp_played.insert((*id).to_string(), 1);
        }
        (t, calls)
    }

    #[test]
    fn constructed_record_carries_opp_archetype() {
        let (mut t, calls) = tracker("GT_RANKED", &["A", "B"]);
        t.cs.my_player_id = 1;
        t.cs.heroes.insert(1, "NEW_MAGE_SKIN".into());
        t.cs.heroes.insert(2, "NEW_ROGUE_SKIN".into());
        let rec = t.build_match_record("WON", 9, Some(1), Some(60));
        assert_eq!(rec.extra["myHero"], "NEW_MAGE_SKIN");
        assert_eq!(rec.extra["oppHero"], "NEW_ROGUE_SKIN");
        let arch = rec.opp_archetype.expect("构筑局写入原型");
        assert_eq!(arch.id, "face");
        assert_eq!(arch.cloud_id, Some(815));
        assert_eq!(arch.backfilled, None, "结算判定不带回填标记");
        let seen = calls.lock().map(|c| c.clone()).unwrap_or_default();
        assert_eq!(seen.len(), 1);
        assert_eq!(
            seen[0].1,
            vec!["A".to_string(), "B".to_string()],
            "判定吃对手已打出的牌"
        );
    }

    #[test]
    fn too_few_cards_leave_the_field_empty() {
        let (t, _) = tracker("GT_CASUAL", &["A"]);
        assert_eq!(
            t.build_match_record("LOST", 3, Some(1), Some(60))
                .opp_archetype,
            None
        );
    }

    #[test]
    fn non_constructed_games_are_not_classified() {
        for gt in ["GT_ARENA", "GT_TAVERNBRAWL", "GT_BATTLEGROUNDS"] {
            let (t, calls) = tracker(gt, &["A", "B"]);
            assert_eq!(
                t.build_match_record("WON", 9, Some(1), Some(60))
                    .opp_archetype,
                None,
                "{gt}"
            );
            assert!(
                calls.lock().map(|c| c.is_empty()).unwrap_or(false),
                "{gt} 不进判定"
            );
        }
    }

    #[test]
    fn non_standard_formats_are_not_classified() {
        for ft in [Some("FT_WILD"), Some("FT_TWIST"), None] {
            let (mut t, calls) = tracker("GT_RANKED", &["A", "B"]);
            t.cs.meta.format_type = ft.map(str::to_owned);
            assert_eq!(
                t.build_match_record("WON", 9, Some(1), Some(60))
                    .opp_archetype,
                None,
                "{ft:?}"
            );
            assert!(
                calls.lock().map(|c| c.is_empty()).unwrap_or(false),
                "{ft:?} 不进判定"
            );
        }
    }

    #[test]
    fn without_archetype_db_the_field_is_absent() {
        let mut t = Tracker::new(Box::new(MapCardsDb::default()));
        t.cs.meta.game_type = Some("GT_RANKED".into());
        t.cs.opp_played.insert("A".into(), 1);
        t.cs.opp_played.insert("B".into(), 1);
        assert_eq!(
            t.build_match_record("WON", 9, Some(1), Some(60))
                .opp_archetype,
            None
        );
    }
}

#[cfg(test)]
mod tests {
    use super::match_source_key;
    use crate::log::time::{
        day_start_ms, log_time_of_day_ms, session_day_start_ms, LogDayCursor, DAY_ROLLBACK_MS,
    };

    #[test]
    fn parses_log_time_of_day() {
        assert_eq!(log_time_of_day_ms(Some("01:02:03")), Some(3_723_000));
        assert_eq!(log_time_of_day_ms(Some("1:02:03.5")), Some(3_723_500));
        // 炉石写 7 位 100ns：只取前 3 位
        assert_eq!(log_time_of_day_ms(Some("00:00:00.1234567")), Some(123));
        assert_eq!(log_time_of_day_ms(Some("00:00:00.05")), Some(50));
        assert_eq!(log_time_of_day_ms(Some("bad")), None);
        assert_eq!(log_time_of_day_ms(Some("1:2:3")), None);
        assert_eq!(log_time_of_day_ms(None), None);
    }

    #[test]
    fn utc_day_start_floors_to_midnight() {
        let ms = 1_789_819_200_000; // 2026-09-19T12:00:00Z（金标 nowMs）
        let start = day_start_ms(ms);
        assert_eq!(ms - start, 12 * 60 * 60 * 1000);
        assert_eq!(day_start_ms(start), start);
    }

    #[test]
    fn session_dir_date_matches_epoch_days() {
        // 1970-01-02 = 1 天
        assert_eq!(session_day_start_ms("x_1970_01_02_03"), 0);
        let d = session_day_start_ms("Hearthstone_2026_09_19_12_00_00");
        assert_eq!(d, day_start_ms(1_789_819_200_000));
        assert_eq!(session_day_start_ms("no-date-here"), 0);
    }

    #[test]
    fn cursor_advances_only_on_real_rollback() {
        let mut c = LogDayCursor::default();
        assert!(!c.active());
        c.reset(1_000_000_000);
        assert!(c.active());
        let limit = 1_000_000_000 + 10 * DAY_ROLLBACK_MS;
        let a = c.resolve(5 * DAY_ROLLBACK_MS, limit);
        // 小幅乱序不跨日，且单调水位不回退
        let b = c.resolve(5 * DAY_ROLLBACK_MS - 1000, limit);
        assert_eq!(b, a);
    }

    /// IR-A-01：单调水位只在同一局内生效——新的一局开局放掉上一局的结束时刻；同一局内照旧钳制，
    /// 回退超 1 h 照旧进日。
    #[test]
    fn cursor_watermark_is_released_between_games() {
        const HOUR: i64 = DAY_ROLLBACK_MS;
        const MINUTE: i64 = 60_000;
        let day = 20_000 * 24 * HOUR;
        let limit = day + 48 * HOUR;
        let mut c = LogDayCursor::new();
        c.reset(day);
        // A：20:00 → 20:04
        c.begin_game();
        assert_eq!(c.resolve(20 * HOUR, limit), day + 20 * HOUR);
        assert_eq!(
            c.resolve(20 * HOUR + 4 * MINUTE, limit),
            day + 20 * HOUR + 4 * MINUTE
        );
        // 同一局内的小幅乱序仍被水位钳住
        assert_eq!(
            c.resolve(20 * HOUR + 2 * MINUTE, limit),
            day + 20 * HOUR + 4 * MINUTE
        );
        // B：19:45 开局（比 A 结束早 19 min，判不出跨日）——不得被钳到 A 的结束时刻
        c.begin_game();
        assert_eq!(
            c.resolve(19 * HOUR + 45 * MINUTE, limit),
            day + 19 * HOUR + 45 * MINUTE
        );
        assert_eq!(
            c.resolve(19 * HOUR + 49 * MINUTE, limit),
            day + 19 * HOUR + 49 * MINUTE
        );
        // 真跨日（回退超 1 h）照旧进一天
        c.begin_game();
        assert_eq!(c.resolve(10 * HOUR, limit), day + 24 * HOUR + 10 * HOUR);
    }

    #[test]
    fn source_key_is_deterministic_and_distinct() {
        let a = match_source_key("sess", "12:00:00.0");
        assert_eq!(a, match_source_key("sess", "12:00:00.0"));
        assert_ne!(a, match_source_key("sess", "12:00:00.1"));
        assert_ne!(a, match_source_key("sess2", "12:00:00.0"));
        assert_eq!(a.len(), 64);
        // 与 TS 的 `createHash('sha256').update(`${key}\0${logTime}`)` 等价
        assert_eq!(a, crate::util::sha256_hex(b"sess\x0012:00:00.0"));
    }

    /// WP-4E：片段归档键与开局时写进 `cs.match_source_key` 的同一口径——会话键取目录名、转小写，
    /// 两种路径分隔符与末尾分隔符都不影响结果；会话键为空时没有来源键。
    #[test]
    fn session_source_key_uses_lowercased_dir_name() {
        let lt = "21:37:31.5476207";
        let got = super::match_source_key_for_session(
            "C:\\Games\\Logs\\Hearthstone_2026_09_10_21_35_00\\",
            lt,
        );
        assert_eq!(
            got,
            Some(match_source_key("hearthstone_2026_09_10_21_35_00", lt))
        );
        assert_eq!(
            super::match_source_key_for_session("Logs/Hearthstone_2026_09_10_21_35_00", lt),
            got
        );
        assert_eq!(super::match_source_key_for_session("", lt), None);
    }
}

/* ═══════════ 今日会话摘要（archive/electron-ts:src/main/sessionRecap.ts） ═══════════ */

/// [`session_recap_from`] 需要的战绩行（TS 的
/// `{ ts, result, bgPlace?, bgRating? }` 结构化子集）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SessionMatchRow<'a> {
    pub ts: i64,
    pub result: &'a str,
    pub bg_place: Option<i64>,
    pub bg_rating: Option<i64>,
    /// 战棋 Duo 局（B3-11：名次 1–4、独立的 Duo 分，汇总单独分桶）
    pub duo: bool,
    /// 战棋局（单人或 Duo；IR-H2-04）：今日胜负 / 连胜不数它（`result` 的「前四记 WON」不算胜），
    /// 战棋只进单人 / Duo 两个名次桶。`duo = true` 也按战棋算。
    pub battlegrounds: bool,
}

/// TS `matchStreakFrom`：从最新记录往回数同结果次数；平局打断。
fn match_streak_from(rows: &[SessionMatchRow<'_>]) -> Option<StreakVM> {
    let mut newest: Vec<&SessionMatchRow<'_>> = rows.iter().collect();
    // TS 用 `sort((a,b)=>b.ts-a.ts)`：Array.prototype.sort 是稳定排序，`sort_by_key` 同样稳定
    newest.sort_by_key(|m| std::cmp::Reverse(m.ts));
    let first = newest.first()?.result;
    let result = match first {
        "WON" => StreakResult::Won,
        "LOST" => StreakResult::Lost,
        _ => return None,
    };
    let mut count = 0;
    for m in newest {
        if m.result != first {
            break;
        }
        count += 1;
    }
    (count > 0).then_some(StreakVM { result, count })
}

/// TS `sessionRecapFrom`：今日会话摘要（本地日历日）。
///
/// `local_day_start` 与 [`Tracker::local_offset`] 同一注入口径
/// （TS 是 `new Date(now).setHours(0,0,0,0)`）。
#[must_use]
pub fn session_recap_from(
    matches: &[SessionMatchRow<'_>],
    now: i64,
    local_day_start: &dyn Fn(i64) -> i64,
) -> SessionRecapVM {
    let start_ts = local_day_start(now);
    let today: Vec<SessionMatchRow<'_>> = matches
        .iter()
        .copied()
        .filter(|m| m.ts >= start_ts)
        .collect();
    let mut wins = 0;
    let mut losses = 0;
    let mut tied = 0;
    let mut solo = BgRecapBucket::new(8);
    let mut duo = BgRecapBucket::new(4);
    // IR-H2-04（用户拍板：战棋拆出总胜负）：胜负 / 连胜只数非战棋局；当天只打了战棋时三者全 0，
    // 界面走空态、只显示战棋指标（与战绩页、悬浮层「今日 W-L」同口径）
    let mut decided: Vec<SessionMatchRow<'_>> = Vec::with_capacity(today.len());
    for m in &today {
        if !(m.battlegrounds || m.duo) {
            match m.result {
                "WON" => wins += 1,
                "LOST" => losses += 1,
                "TIED" => tied += 1,
                _ => {}
            }
            decided.push(*m);
        }
        // B3-11：Duo 与单人名次口径不同（1–4 / 1–8）、分数也是两套，分桶统计
        let bucket = if m.duo { &mut duo } else { &mut solo };
        bucket.add(m);
    }
    let streak = match_streak_from(&decided);
    SessionRecapVM {
        wins,
        losses,
        tied,
        streak,
        bg_games: solo.games,
        bg_avg_place: solo.avg_place(),
        bg_places: (solo.games > 0).then(|| solo.places.clone()),
        bg_top1: (solo.games > 0).then_some(solo.top1),
        bg_top4: (solo.games > 0).then_some(solo.top_n(4)),
        bg_rating_delta: solo.rating_delta(),
        bg_duo_games: (duo.games > 0).then_some(duo.games),
        bg_duo_avg_place: duo.avg_place(),
        bg_duo_top1: (duo.games > 0).then_some(duo.top1),
        bg_duo_top2: (duo.games > 0).then_some(duo.top_n(2)),
        bg_duo_rating_delta: duo.rating_delta(),
        // WP-4B（F1-04）：会话回顾的 Duo 名次墙（4 档）
        bg_duo_places: (duo.games > 0).then(|| duo.places.clone()),
    }
}

/// 今日战棋一个模式的累计（B3-11）。
struct BgRecapBucket {
    games: i64,
    sum: i64,
    top1: i64,
    places: Vec<i64>,
    rated: Vec<(i64, i64)>,
}

impl BgRecapBucket {
    fn new(slots: usize) -> Self {
        Self {
            games: 0,
            sum: 0,
            top1: 0,
            places: vec![0; slots],
            rated: Vec::new(),
        }
    }

    fn add(&mut self, m: &SessionMatchRow<'_>) {
        if let Some(place) = m.bg_place.filter(|p| *p > 0) {
            self.sum += place;
            self.games += 1;
            let slots = self.places.len() as i64;
            let idx = (place.clamp(1, slots) - 1) as usize;
            self.places[idx] += 1;
            if place == 1 {
                self.top1 += 1;
            }
        }
        if let Some(rating) = m.bg_rating.filter(|r| *r > 0) {
            self.rated.push((m.ts, rating));
        }
    }

    fn top_n(&self, n: usize) -> i64 {
        self.places.iter().take(n).sum()
    }

    fn avg_place(&self) -> Option<f64> {
        (self.games > 0).then(|| (self.sum as f64 / self.games as f64 * 10.0).round() / 10.0)
    }

    fn rating_delta(&self) -> Option<i64> {
        if self.rated.len() < 2 {
            return None;
        }
        let mut rated = self.rated.clone();
        rated.sort_by_key(|(ts, _)| *ts);
        Some(rated[rated.len() - 1].1 - rated[0].1)
    }
}

impl Tracker {
    /// 今日会话摘要（TS `sessionRecapFrom(matches.list(), now)`）。
    ///
    /// 战绩来自 `hm-data::matches`，故由调用方把行喂进来；
    /// 时钟与本地时区走 [`Tracker`] 上的两个注入点。
    #[must_use]
    pub fn session_vm(&self, matches: &[SessionMatchRow<'_>]) -> SessionRecapVM {
        session_recap_from(matches, self.now_ms(), &|ts| {
            self.local_offset.local_day_start_ms(ts)
        })
    }
}

#[cfg(test)]
mod session_tests {
    use super::{session_recap_from, SessionMatchRow};
    use crate::log::time::day_start_ms;
    use crate::types::StreakResult;

    const DAY: i64 = 24 * 60 * 60 * 1000;

    #[test]
    fn recap_counts_only_today_and_derives_streak() {
        let now = 1_789_819_200_000; // 2026-09-19T12:00:00Z
        let today = day_start_ms(now);
        let rows = [
            SessionMatchRow {
                ts: today - DAY,
                result: "WON",
                ..SessionMatchRow::default()
            },
            SessionMatchRow {
                ts: today + 1,
                result: "LOST",
                ..SessionMatchRow::default()
            },
            SessionMatchRow {
                ts: today + 2,
                result: "WON",
                ..SessionMatchRow::default()
            },
            SessionMatchRow {
                ts: today + 3,
                result: "WON",
                ..SessionMatchRow::default()
            },
            SessionMatchRow {
                ts: today + 4,
                result: "TIED",
                ..SessionMatchRow::default()
            },
        ];
        let vm = session_recap_from(&rows, now, &day_start_ms);
        assert_eq!((vm.wins, vm.losses, vm.tied), (2, 1, 1), "昨天那局不计");
        // 最新一条是 TIED → 连胜链被打断
        assert!(vm.streak.is_none());
        assert_eq!(vm.bg_games, 0);
        assert!(vm.bg_places.is_none());
        assert!(vm.bg_duo_places.is_none(), "没有 Duo 局不给 Duo 名次墙");
    }

    #[test]
    fn recap_aggregates_bg_places_and_rating_delta() {
        let now = 1_789_819_200_000;
        let today = day_start_ms(now);
        let rows = [
            SessionMatchRow {
                ts: today + 1,
                result: "WON",
                bg_place: Some(1),
                bg_rating: Some(8000),
                duo: false,
                battlegrounds: true,
            },
            SessionMatchRow {
                ts: today + 2,
                result: "WON",
                bg_place: Some(4),
                bg_rating: None,
                duo: false,
                battlegrounds: true,
            },
            SessionMatchRow {
                ts: today + 3,
                result: "LOST",
                bg_place: Some(7),
                bg_rating: Some(8120),
                duo: false,
                battlegrounds: true,
            },
        ];
        let vm = session_recap_from(&rows, now, &day_start_ms);
        assert_eq!(vm.bg_games, 3);
        assert_eq!(vm.bg_top1, Some(1));
        assert_eq!(vm.bg_top4, Some(2));
        assert_eq!(vm.bg_rating_delta, Some(120));
        let avg = vm.bg_avg_place.expect("有战棋局就有场均");
        assert!((avg - 4.0).abs() < 1e-9, "(1+4+7)/3 = 4.0，四舍五入到一位");
        assert_eq!(
            vm.bg_places,
            Some(vec![1, 0, 0, 1, 0, 0, 1, 0]),
            "名次墙下标 0 = 第 1 名"
        );
        // IR-H2-04：三局全是战棋——前四记 WON 不再算胜，今日胜负为空、没有连串（界面走空态）
        assert_eq!((vm.wins, vm.losses, vm.tied), (0, 0, 0));
        assert!(vm.streak.is_none(), "战棋局不进连胜 / 连败");
    }

    /// IR-H2-04（用户拍板：战棋拆出总胜负）：今日胜负与连胜只数非战棋局——战棋前四（`WON`）不算胜，
    /// 也不接在构筑连胜后面；战棋照常进单人 / Duo 两个名次桶。
    #[test]
    fn session_recap_wl_and_streak_exclude_battlegrounds() {
        let rows = [
            SessionMatchRow {
                ts: 10,
                result: "WON",
                ..SessionMatchRow::default()
            },
            SessionMatchRow {
                ts: 20,
                result: "LOST",
                ..SessionMatchRow::default()
            },
            // 两局最新的战棋都是前四（WON）：旧实现今日 3-1、连胜 2
            SessionMatchRow {
                ts: 30,
                result: "WON",
                bg_place: Some(2),
                bg_rating: None,
                duo: false,
                battlegrounds: true,
            },
            SessionMatchRow {
                ts: 40,
                result: "WON",
                bg_place: Some(1),
                bg_rating: None,
                duo: true,
                battlegrounds: true,
            },
        ];
        let vm = session_recap_from(&rows, 100, &|_| 0);
        assert_eq!((vm.wins, vm.losses, vm.tied), (1, 1, 0), "今日胜负只数构筑");
        let s = vm.streak.expect("最新一局构筑是负");
        assert_eq!(
            (s.result, s.count),
            (StreakResult::Lost, 1),
            "战棋前四不算连胜"
        );
        assert_eq!(vm.bg_games, 1, "单人战棋照常进名次桶");
        assert_eq!(vm.bg_top4, Some(1));
        assert_eq!(vm.bg_duo_games, Some(1));
        assert_eq!(vm.bg_duo_top2, Some(1));

        // 当天只打了战棋：胜负全 0、无连串（界面据此走空态），战棋指标照常
        let vm = session_recap_from(&rows[2..], 100, &|_| 0);
        assert_eq!((vm.wins, vm.losses, vm.tied), (0, 0, 0));
        assert!(vm.streak.is_none());
        assert_eq!(vm.bg_avg_place, Some(2.0));
    }

    /// B3-11：今日摘要按单人 / Duo 分桶——Duo 名次 1–4、以前二为胜、分数是另一套，不混进单人的
    /// 前四率、场均名次与分差。
    #[test]
    fn session_recap_keeps_duo_in_its_own_bucket() {
        let rows = [
            SessionMatchRow {
                ts: 10,
                result: "LOST",
                bg_place: Some(6),
                bg_rating: Some(6000),
                duo: false,
                battlegrounds: true,
            },
            SessionMatchRow {
                ts: 20,
                result: "WON",
                bg_place: Some(3),
                bg_rating: Some(6050),
                duo: false,
                battlegrounds: true,
            },
            SessionMatchRow {
                ts: 30,
                result: "WON",
                bg_place: Some(2),
                bg_rating: Some(4200),
                duo: true,
                battlegrounds: true,
            },
            SessionMatchRow {
                ts: 40,
                result: "LOST",
                bg_place: Some(4),
                bg_rating: Some(4150),
                duo: true,
                battlegrounds: true,
            },
        ];
        let vm = session_recap_from(&rows, 100, &|_| 0);
        assert_eq!(vm.bg_games, 2, "单人桶只算单人局");
        assert_eq!(vm.bg_top4, Some(1));
        assert_eq!(vm.bg_avg_place, Some(4.5));
        assert_eq!(vm.bg_rating_delta, Some(50), "单人分差不混 Duo 分");
        assert_eq!(vm.bg_duo_games, Some(2));
        assert_eq!(vm.bg_duo_top2, Some(1), "Duo 以前二为胜");
        assert_eq!(vm.bg_duo_avg_place, Some(3.0));
        assert_eq!(vm.bg_duo_rating_delta, Some(-50));
        // WP-4B（F1-04）：会话回顾的 Duo 名次墙，4 档（第 2 名、第 4 名各一局）
        assert_eq!(vm.bg_duo_places, Some(vec![0, 1, 0, 1]));
        assert_eq!(
            vm.bg_places.as_ref().map(Vec::len),
            Some(8),
            "单人墙仍是 8 档"
        );
    }
}

/// 已发布的会话战绩行；不包含备注、回放与持久化扩展字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub ts: i64,
    pub result: String,
    pub bg_place: Option<i64>,
    pub bg_rating: Option<i64>,
    /// 战棋 Duo 局（B3-11：今日摘要按单人 / Duo 分桶）
    pub duo: bool,
    /// 战棋局（单人或 Duo；IR-H2-04：今日胜负 / 连胜不数战棋）
    pub battlegrounds: bool,
}
