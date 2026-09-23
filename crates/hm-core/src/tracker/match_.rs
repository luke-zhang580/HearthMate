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
            deck_name: (!self.active_name.is_empty()).then(|| self.active_name.clone()),
            deck_code: self.active_code.clone(),
            duration_sec: duration_override_sec.unwrap_or_else(|| {
                if self.game_start_wall != 0 {
                    ((now - self.game_start_wall) as f64 / 1000.0).round() as i64
                } else {
                    0
                }
            }),
            my_played: Some(self.played_list(&self.cs.my_played)),
            opp_played: Some(self.played_list(&self.cs.opp_played)),
            timeline: (!self.bg.bg_mode).then(|| self.cs.play_timeline.clone()),
            coin_play: self.cs.opening_coin_play,
            ..MatchRecord::default()
        };

        if self.bg.bg_mode {
            // 战棋 TURN 每个「商店+战斗」循环推进 2
            rec.turns = (turns as f64 / 2.0).ceil() as i64;
            let my_hero = self
                .bg
                .heroes_bg
                .values()
                .find(|h| h.player_id == self.cs.my_player_id);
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
                    // 战棋以前四为胜
                    rec.result = if place <= 4 { "WON" } else { "LOST" }.to_string();
                }
            }
            // `bgLastCombat` 由落库点接（`bg::view::snapshot_bg_board_export`）——它要 `bgVM()`，
            // 而 `bgVM()` 是 `&mut self`，这个函数拿的是 `&self`。
        }
        rec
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
    let mut bg_sum = 0;
    let mut bg_games = 0;
    let mut bg_top1 = 0;
    let mut bg_top4 = 0;
    let mut bg_places = vec![0i64; 8];
    let mut rated: Vec<(i64, i64)> = Vec::new();
    for m in &today {
        match m.result {
            "WON" => wins += 1,
            "LOST" => losses += 1,
            "TIED" => tied += 1,
            _ => {}
        }
        if let Some(place) = m.bg_place.filter(|p| *p > 0) {
            bg_sum += place;
            bg_games += 1;
            let idx = (place.clamp(1, 8) - 1) as usize;
            bg_places[idx] += 1;
            if place == 1 {
                bg_top1 += 1;
            }
            if place <= 4 {
                bg_top4 += 1;
            }
        }
        if let Some(rating) = m.bg_rating.filter(|r| *r > 0) {
            rated.push((m.ts, rating));
        }
    }
    let streak = match_streak_from(&today);
    let bg_rating_delta = if rated.len() >= 2 {
        rated.sort_by_key(|(ts, _)| *ts);
        Some(rated[rated.len() - 1].1 - rated[0].1)
    } else {
        None
    };
    SessionRecapVM {
        wins,
        losses,
        tied,
        streak,
        bg_games,
        bg_avg_place: (bg_games > 0)
            .then(|| (bg_sum as f64 / bg_games as f64 * 10.0).round() / 10.0),
        bg_places: (bg_games > 0).then_some(bg_places),
        bg_top1: (bg_games > 0).then_some(bg_top1),
        bg_top4: (bg_games > 0).then_some(bg_top4),
        bg_rating_delta,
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
            },
            SessionMatchRow {
                ts: today + 2,
                result: "WON",
                bg_place: Some(4),
                bg_rating: None,
            },
            SessionMatchRow {
                ts: today + 3,
                result: "LOST",
                bg_place: Some(7),
                bg_rating: Some(8120),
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
        let s = vm.streak.expect("最新是 LOST");
        assert_eq!((s.result, s.count), (StreakResult::Lost, 1));
    }
}
